# 0044: Health and notifications: checks and delivery in the core, measurements in their own file, alerts without the daemon

Status: Accepted (2026-12-17) by the owner, as written, with the recommended answer to each open decision (open decisions 1 to 5: B, yes, yes, yes, yes). Nothing is built, measured or run on a server yet. Not tested on hardware yet.
Issue: hobnix/core#1380 (gap 5 of docs/PLAN-core-daemon-migration.md; needed before P7 of the health area, #1440). Related: ADR 0002, 0005, 0034
(Decided 14, Planned 15), 0036, 0038, 0041, 0042, 0043, docs/PLAN-core-daemon.md (5.5, 6.2 "Measurements are not events", 11). #1514 (integrations),
#1515 (dashboards) and #1513 (Core API) are only read here; nothing for them is built in 0.15.

This record changes no accepted record. Where it touches one it says so, and the change takes effect only when the owner accepts it.

## Context
What is true today (read on `develop`, 2026-12-14):

- **Checks and problems.** `scripts/health-check.sh` (694 lines, timer every 15 minutes) builds a set of problems, each a stable key (`backup:stale`,
  `detached:<disk>`, ...) with a text, from files (`backup.state`, `selftest.state`), `systemctl is-failed`, `state.sh problems` (SMART levels), capacity
  forecasts (`scripts/forecast.py`, reads `usage`) and the `[[health]]` checks of the packages that are on (`scripts/lib/pkg_slots.py`). It sends only when
  the set changes; unchanged problems are sent again once a day (`remind=86400`). `--list` is the machine-readable form behind `hs health ack` and the web
  Health page; columns are only added at the end.
- **Acknowledgements** are the file `/var/lib/hs/health-ack` (key, time, until, who); the first-seen time of a key is `health-since`; the last set is
  `health.state`. All three are plain files.
- **Delivery.** `scripts/notify.sh` takes title, message, priority and category, applies the quiet hours (`quietHours`: below `high` a message waits;
  `high` and `urgent` go at once; the heartbeat never waits), holds and flushes, and calls the channels (`/var/lib/hs/notify-channels`, providers
  `scripts/notify/{ntfy,email,matrix}.sh`, the only `curl`). Routing of event kinds is `scripts/lib/notify-rules.tsv`, matched by
  `event-notify.py` every 30 seconds.
- **Failure alerts.** Every scheduled job has `onFailure -> hs-notify-failure@<unit>.service`, which calls `notify.sh`. `job-failure-push.sh` pushes
  failed job records.
- **Measurements** are tables of `state.db` (`scripts/state-db.py`): `disks` (identity and role), `smart` (readings; every reading 30 days, then one a
  day, deleted after 400 days), `baseline` (last reading and level per disk), `usage` (fill level per key, one reading an hour, read for forecasts),
  `samples` (cpu, mem, gpu, rx, tx), `hours` (hourly averages, the newest 72 kept) and `meta` (the schema). The owner decided on 2026-11-27 (#1337) that
  they stay in `state.db` in step P2, count as "backed up", and that this design says where they go later.
- **Plan 6.2** already says what is kept for ever: daily disk health and capacity trends, and for temperatures the daily low, average and high. Detailed
  and frequent measurements belong to the `metrics` capability (Prometheus on the host).
- ADR 0034 Decided 14 says: alerts do not need the daemon, `hs-notify-failure@` stays independent, the daemon itself is watched. The migration map
  keeps `notify.sh` for `hs-notify-failure@` after everything else has moved.

## Decision (proposed)

### Checks, problems, acknowledgements
1. **H1. A check is Rust in the core.** One hand-written list `hobnix_core::health::checks()` (the same shape as `ops::all()`, ADR 0036 OP2), each check
   a read: `fn run(&Host) -> Vec<Problem>`. A `Problem` has a stable `key` (`<area>:<what>[:<target>]`, never translated), a `level` (`warn` or `bad`),
   an English `text` with the next step, and the `target` resource (ADR 0036 OP5). The text of a problem is never translated (rule of
   `.claude/rules/commands.md`). A check that cannot run reports `unknown` for its own key; it never reports "healthy" by silence. (Test over the list:
   keys are unique and well formed.)
2. **H2. Package checks are data.** `[[health]]` of a package stays a declared read in its manifest (ADR 0045 gives it the same entry form as an
   operation). The core runs it with a time limit and shows the result as a problem named by the package. A package can add problems and info rows,
   never remove or change a core problem.
3. **H3. Who runs a check.** The timer `hs-health` stays a systemd timer (plan 11, decided 2026-11-27) and starts `hobnix health check`. The daemon
   never replaces it; the daemon may only run the same function earlier after an event (a disk event, a failed job) to shorten the time to an alert. With
   `hobnixd` stopped the timer still works, because the CLI links the core (ADR 0033 D4).
4. **H4. Problem state is one table.** The current set lives in `state.db` table `problems` (key, level, text, first_seen, last_seen, last_sent,
   acked_by, acked_until). It replaces `health.state`, `health-since` and `health-ack`. It is runtime state that a restart must keep (an acknowledgement
   cannot be rebuilt), so it is backed up with the SQLite backup (ADR 0042 item 5). `hs sys health --list` keeps its columns; the shell fallback of
   H12 reads the same table with `sqlite3`.
5. **H5. What a change of the set does.** A problem that appears or clears writes one event (`health.problem`, `health.clear`; class `important` for
   `bad` and for disk or data problems, `normal` otherwise; ADR 0042 classes) into `history.db`. Repeats of the same key are combined by the rule of
   ADR 0034 Planned 15. The push goes through H8. "Sends only when the set changes, and once a day for unchanged problems" stays.
6. **H6. Acknowledgement** is an operation (`health ack`, role `app-manager`, reads and changes only the table `problems`, `safe-to-repeat`). It can
   have an end time. It does not delete the problem, it stops the push and the count. It ends by itself when the problem clears. It needs no typed
   confirmation (it destroys nothing). The record of who acknowledged is the event `health.ack`.

### Channels, rules, quiet hours
7. **H7. Channels and rules are configuration, delivery is a core function.** Channel definitions stay files under `/var/lib/hs/notify-channels` (they hold
   credentials, read only through `secret.sh`, never argv or environment). The rules (`notify-rules.tsv`: event kind to category and priority) stay a
   shipped table, with the per-kind override of today. The quiet hours stay one setting, `quietHours`. Providers are small programs that receive the
   message on stdin and the channel name; the core starts them through the system layer (ADR 0036 SA1). `curl` stays confined to the providers.
8. **H8. One delivery path.** `hobnix notify send <title> <message> <priority> <category>` (core function `notify::deliver`) is the only code that
   decides quiet hours, hold, flush, class (`alarm`, `status`, `heartbeat`), minimum priority per channel and digest. Event notifications (moved into
   `hobnixd` in P3), health pushes, job failure pushes and `hs-notify-failure@` all call it. `notify.sh` stays a thin wrapper while a caller needs it.
9. **H9. Quiet hours do not hold what matters.** `high` and `urgent` pass at once and the heartbeat always passes (as today). The held messages are
   kept in a small file in `/var/lib/hs` and flushed as one message when the window ends, by the next call or by the health timer, so a stopped daemon
   delays nothing beyond the window.
10. **H10. Push defaults of plan 5.5.** The answer for the open row of plan 5.5 (a failed quick job that nobody watches): **push it** when the job was
    started by a person who has no open session, or by a timer, a hook or a package; a quick failure that a person sees in the page or the CLI gets no
    push. (Decision for the owner, see "Open decisions".)
11. **H11. Retries.** A delivery that fails is retried at the next health run for the same message, at most three times; after that a `notify.failed`
    event (class `important`) is written and the problem `notify:channel:<name>` is raised. A channel that is down must not hide that it is down.

### What runs without the daemon
12. **H12. Independence.** Without `hobnixd`: the health timer (H3), `hs-notify-failure@` (a unit that calls `hobnix notify send` and falls back to
    `scripts/notify.sh` where there is no binary, as the shell job fallback of ADR 0043), the UPS, ZED and udev hooks, the heartbeat and `hs health ack`
    through the CLI. They need `state.db` and the channel files, not the daemon. The daemon is watched by a unit check: `hobnixd` failed or not running
    is a `bad` problem raised by the timer, and by `hs-notify-failure@hobnixd.service`.
13. **H13. Database failure.** If `state.db` is full or damaged, the health run still sends: it computes the set in memory, sends what it finds
    "new" against the last set it can read, and reports `bad` `state:db` (ADR 0034 Decided 14: the repair list and the journal). A push for a damaged
    database cannot depend on the database.

### Measurements
14. **H14. Measurements are not events and not job history.** They get their own file, **`measurements.db`** in `/var/lib/hs`, opened only by the core.
    `smart`, `usage`, `samples` and `hours` move there (the time series). `disks`, `baseline` and `meta` stay in `state.db`: they are the current
    facts about disks, a row per disk, not a series. The move happens in P7 of the health area, not before; until then the owner's decision of
    2026-11-27 holds (`state.db`). It follows ADR 0043's way: copy in one transaction per batch, old tables stay one release and are renamed
    afterwards, a setting selects the writer and the way back is tested with a fixture.
15. **H15. Why not `history.db`.** The housekeeping of `history.db` frees space by dropping details and normal events under a storage limit (plan
    6.2); measurements must not compete with that and need no transaction with jobs and events. A measurement writer writes every few minutes; a job
    end writes once. Separate files keep the failure of one from stopping the other.
16. **H16. Backup.** `measurements.db` is copied with the SQLite online backup, like `history.db` and `state.db`, and its restore is tested on a copy. It
    holds what cannot be measured again.
17. **H17. Retention and aggregation** (starting values, adjusted after measuring):

    | Data | Raw | Then | Permanent |
    |---|---|---|---|
    | SMART readings per disk (`smart`) | every reading 30 days | one a day (as today) | one a day, no age limit (today: deleted after 400 days) |
    | Fill levels per pool or volume (`usage`) | hourly, 90 days | one a day (last and highest) | the daily row |
    | Resource use per node (`samples`, `hours`) | `samples` 48 hours | hourly average and highest, 1 year (today: 72 hours) | daily average, highest and lowest |
    | Temperatures | with SMART and `samples` | daily low, average, high | the daily row |
    | App statistics (for example playback minutes, #1514) | the packages' `metric` events, 35 days | counts per day and kind in `daily_totals` | the daily row; monthly per person as `rollups` today |

    Cost for orientation, not measured: a daily row of about 50 bytes per disk and per series is about 20 KB a year and disk.
18. **H18. Who reads what, later (#1513, #1515).** Dashboards and the Core API may read **aggregated** rows only: daily and hourly rows of
    `measurements.db` and the daily totals. They never read raw rows, `samples`, a package's `metric` events or live values. **Live values stay
    current only** (the live-state topics, ADR 0026): they are never written into history and a graph of "now" is computed from the hourly rows plus
    the live value, never stored as history. A read goes through the core operations, never into a file. Detailed or frequent series (second by second,
    per process) stay with the `metrics` capability and Prometheus; Hobnix does not grow a second time-series system.
19. **H19. Privacy.** Measurement rows hold no person. App statistics per person follow the removal rule of plan 6.2 ("removed user" mark).

## Consequences
- Easier: one delivery path with one set of quiet-hour and class rules; `bash` health and notify scripts can go in P7 after one release; problem and
  acknowledgement state is one backed-up table instead of three files; graphs for years need no new store.
- Harder: a third database file to open, back up and test; one more migration (the series tables); every caller of `notify.sh` must be found and moved
  (the list is `grep -rn 'notify.sh' scripts`).
- Follows, each a pull request with its own test and a hardware step: (a) `problems` table and the Rust `Problem` type behind the existing
  `--list` shape; (b) `notify::deliver` with the quiet hours and a fixture test of the held and flushed messages; (c) the checks, area by area,
  with a characterization test against today's `health-check.sh` first (ADR 0001); (d) `measurements.db` and the move of the four tables; (e) the
  retention job and the daily tables; (f) `hs-notify-failure@` through the binary with the shell fallback.
- This record needs the owner's answer to the open decisions before step (d). Steps (a) to (c) do not depend on them except decision 1.

## Open decisions (each with a recommendation)
1. **Where the measurements live.** Options: (A) stay in `state.db` for good; (B) their own `measurements.db` (recommended, H14, H15); (C) in
   `history.db`; (D) Prometheus only. Recommended **B** for the series tables only. A is simplest but ties a backed-up, growing series to the file
   that also holds the rebuilt live topics; C competes with the storage limit; D makes the disk trend depend on an optional capability.
2. **SMART daily rows without an age limit** (today 400 days). Recommended: yes, one row per disk and day (about 20 KB a year per disk).
3. **Push for a failed quick job that nobody watches** (plan 5.5 open row). Recommended: push (H10).
4. **Retry limit of three** and the problem `notify:channel:<name>` for a channel that is down (H11). Recommended: yes.
5. **Hourly resource rows for one year** instead of 72 hours (H17). Recommended: yes; it is what long-term graphs need and is a few MB.

## Open points
- The exact table layouts and column names of `problems`, `measurements.db` and the daily tables are decided in the pull requests of steps (a) and (d).
- The format of the dashboard and integration reads (#1513, #1514, #1515) is not decided here; only which data they may read (H18).
- Whether `hs health` rows of the `sys` contract are kept as they are until P7 ends: yes (a machine-readable contract with the web interface).

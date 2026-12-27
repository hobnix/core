# 0041: `hobnixd`, the job monitor and the background programs one at a time

Status: Accepted (2026-12-27) by the owner.
Issue: hobnix/core#1341. Related: ADR 0026 (decision 9), 0033 (D2, D5, D6, P-c, P-g, P-h), 0035 (item 3), 0036 (SA1, SA5, SA7, SA10), 0037
(rule 8), 0038 (decision table, item 9), 0040; #1340 (records in the database), #1429 (`hobnix-web`).

Status note (2026-12-27): the daemon is built in part (`rust/hobnix-daemon`, unit `hobnixd`). A search of the code, not a review of every rule,
showed these differences, which the code decides: the `web` role exists (#1429, rule 1); the runtime directory is 0750 so that `hobnix-web`
reaches `web.sock` (rules 11 and 14 say 0700); the key of rule 17 is `daemonLiveCollect`, not `daemonLive`. The extension host (rule 16) has not
moved, so there is no `daemonExtHost`. Not tested on hardware yet.

## Context
- No daemon exists. Background work is one program per systemd unit: `hs-unit-watch` (scripts/unit-watch.py), the 30 s timer `hs-event-notify`
  (scripts/event-notify.sh, scripts/event-notify.py), the live collector `hs-live` (scripts/live-collect.py, writes the `live`/`topics` tables
  of `state.db`), the extension host `hs-ext-boot` and the `hs-ext-svc@` bridge (scripts/lib/ext_service.py), all in configuration.nix.
- A job is a systemd unit (`systemd-run`, ADR 0033 D6). Shell jobs write their record in scripts/lib/job.sh; core jobs in
  rust/hobnix-core/src/runner/store_book.rs. A record whose job died without a word is ended only at boot, by `hs-job-reconcile`
  (scripts/job-reconcile.sh, rust/hobnix-core/src/jobs/reconcile.rs, rule "began after this boot: not a restart victim").
- `hobnix-core` is blocking and has no Tokio (ADR 0036 SA5; rust/hobnix-core/tests/dependencies.rs). Its fakes
  (rust/hobnix-core/src/system/fake.rs) are `#[cfg(test)]` only, so another crate cannot use them (SA10 asks for a feature).
- ADR 0038 leaves open, in its item 9 rows: "the job saves state and events, then pokes the daemon; a periodic look catches a lost poke" and
  "the job monitor follows systemd, corrects a dead job's record, reloads after a daemon restart". ADR 0040 leaves open where the core sends
  events once the daemon exists. ADR 0033 D5 asks for one binary with the daemon and `hobnix-web`, two units.

## Decision
Crate and binary
1. One crate `rust/hobnix-daemon` (workspace member, `[lints] workspace = true`) builds one binary `hobnixd`. Its first word chooses the role:
   `daemon` (also with no word) runs as root in unit `hobnixd`; `web` runs as the unprivileged user `hobnix-web` in its own unit and is added by
   #1429. Until then `web` is refused with exit 2. Test: `hobnixd` and `hobnixd daemon` start the daemon; `hobnixd web` exits 2.
2. `hobnix-core` gains no dependency and no Tokio. The messages between the two roles (#1429) are plain types in `hobnix-core`; the transport is
   in `hobnix-daemon`. Test: `cargo tree -p hobnix-core` lists no `tokio`.
3. The daemon role uses Tokio with `rt-multi-thread`, `macros`, `sync`, `time`, `signal` only. Programs and sockets go through `hobnix_core::system`
   (SA1) under `spawn_blocking`; a follower (SA7) runs on its own thread and sends lines into a bounded channel. The features the web role needs are
   decided in #1429. Test: rust/hobnix-core/tests/system_boundary.rs scans `rust/hobnix-daemon/src` too and finds no own program or socket call.
4. `hobnix-core` has a feature `fake` that makes `system::fake` public; only `hobnix-daemon`'s dev-dependencies turn it on.

Actors
5. Actors without a framework (ADR 0033 P-c): a `Supervisor` owns every task handle and one shutdown token; `JobMonitor`, later `UnitWatcher`,
   `Notifier`, `Live`, `ExtHost`. Inboxes are bounded (64); replies are one-shot. No actor holds the only copy of anything: all state is rebuilt
   from records and systemd at each start.
6. On SIGTERM or SIGINT every task stops within 10 s. A task that ends early or panics ends the daemon with exit 1 so that systemd restarts it.
   Test: SIGTERM ends the process within 10 s with exit 0; a panicking fake actor gives exit 1.

Job monitor (answers the ADR 0038 row "job monitor")
7. The monitor reads the active records (queued, running, waiting) at start, then looks every 30 s and on each poke. It asks systemd once per look
   for all units of records older than `jobs::START_GRACE_SECONDS` (`Systemd::unit_states`, at most 200 units per call, 20 s time limit).
   `active`, `activating`, `reloading` and `deactivating` count as alive.
8. A record is ended only when its unit was not alive in two looks at least 10 s apart, and only under the record lock after reading the record
   again (the same code as reconcile, with "seen dead twice" in place of the boot rule; no copy). A cut-off core start ends `failed`; any other
   ends `interrupted` with the error "the job ended without saying so; its unit is no longer running" and `exit` from systemd's `ExecMainStatus`
   when systemd still has it.
9. After the record write the monitor sends the events of ADR 0040 item 4 (`job.failed` without `exit` for a cut-off start, `job.interrupted`
   for the others) and the refresh signal `jobs`. Test: the rows match tests/fixtures/job-events.tsv.
10. A failing systemd answer ends nothing (unknown counts as alive) and writes one journal line per failing look. The monitor never starts, stops
    or repeats a job and never ends a record whose unit is alive. Tests: seen dead once is not ended; alive is never ended; a record that ended
    between the look and the lock is left alone; a job that died while the daemon was down is ended on the first look after start.

Poke (answers the ADR 0038 row "poke")
11. The daemon binds a datagram socket `/run/hobnixd/poke.sock` (directory 0700, socket 0600, root) through `hobnix_core::system::socket`.
    A datagram is one ASCII word of at most 32 bytes: `jobs` or `topics`. Anything else is dropped and counted in at most one journal line per
    minute. A poke carries no data; the daemon reads the record or the table.
12. The core runner pokes after each record write (`system::socket::poke_daemon`); scripts/lib/job.sh pokes after each `hs_job_record` write
    through `hs_poke_daemon`, which runs the hidden CLI word `hobnix poke <word>` (not an `hs` command, no registry row). A poke is best effort;
    the 30 s look covers a lost one. `/run/hs/live.sock` (ADR 0026 decision 9) is not touched.
13. The job still writes its own `job.*` events in 0.15; the daemon relays none (answers ADR 0040's open point for 0.15).

Unit and failure
14. Unit `hobnixd` (not on edge): root, `Type=notify` with `WatchdogSec=60` from the monitor step on (`Type=exec` before it), `Restart=on-failure`,
    `RestartSec=5`, start limit 5 in 300 s, `onFailure` = `hs-notify-failure@hobnixd`, `RuntimeDirectory=hobnixd` (0700, kept), `KillMode=mixed`,
    `TimeoutStopSec=20`, after `hs-job-reconcile`. Jobs are their own transient units, never in the daemon's cgroup. Test: `systemctl restart
    hobnixd` leaves a running `hs-job-*` unit running.
15. With the daemon stopped every command, the web and every job work as today; pokes are lost; dead records are ended at the next daemon start
    or at boot by `hs-job-reconcile`.

Background programs, one per pull request
16. In this order: unit watcher, event notifications, live collector, extension host (last; 0.15). Each moves in its own pull request with a
    characterization test of the old program run against the new actor first.
17. Old and new never run at once: one boolean per part in config/schema.toml (`daemonUnitWatch`, `daemonEventNotify`, `daemonLive`,
    `daemonExtHost`, default true in the beta) turns the old unit off and the actor on; false is the way back for one beta (ADR 0035 item 3). Each
    key goes with its old unit and script before 0.15.0, once the beta's hardware box is ticked.
18. Event notifications alert with the daemon stopped: the timer `hs-event-notify` stays, runs the same core function through
    `hobnix events notify`, and has `ExecCondition` "hobnixd is not active".
19. The live actor writes the `live`, `topics` and `heartbeat` tables of `state.db` as live-collect.py does until P6 (ADR 0033 P-g), as a second
    writer beside `state-db.py`, which keeps the schema until #1340 (P-h: WAL, busy timeout).
20. The daemon reaches Docker by `incus exec docker -- docker events` through the `Incus` exec of the system layer; no Docker socket on the host.

## Consequences
- Dead jobs are corrected within about a minute instead of at the next boot; the record stays the truth and the events follow it.
- Moving a program becomes a sequence of small pull requests with a way back; for one beta each part has two paths.
- Tokio enters the build (Nix build time not measured; plan 14.1 numbers to update) and `cargo deny` sees new crates.
- The daemon becomes a writer of job record files (as reconcile already is) and, from the live step, of `state.db` live tables.
- Follows: the build steps in #1341 (skeleton and unit; monitor and poke; one step per program); #1429 adds the `web` role in the same binary.

ADRs 0033, 0036, 0037 and 0038 are accepted and stay unchanged; this record answers these of their open points:

| Record | Open point | Answer |
|---|---|---|
| 0033 | Open point 1, the poke socket (the web protocol is ADR 0037) | rules 11, 12 |
| 0033 | Open point 5, how the daemon reaches Docker | rule 20 |
| 0036 | Open point 3, how the daemon reaches Docker | rule 20 |
| 0037 | Open point 5, the sockets of the CLI and the jobs | rules 11, 12; a request/answer socket for the CLI waits for P5 |
| 0038 | Item 9, "the job saves state and events, then pokes the daemon" | rules 12, 13 |
| 0038 | Item 9, "the job monitor follows systemd ... reloads after a daemon restart" | rules 7 to 10 |
| 0040 | Where the core sends events once the daemon exists | rule 13, for 0.15 |

## Open points
1. A request/answer socket for the CLI (P5) and the web socket `/run/hobnixd/web.sock` (ADR 0037 rule 8, #1429).
2. How the boundary scan tells Hobnix's own sockets from another service's (ADR 0036 open point 2): not answered here; rule 3 keeps every
   socket of the daemon inside the system layer.
3. Hardening of the unit (`User=`, capabilities) after the P4 measurements; its own issue.
4. Where the job events are sent after 0.15, and whether the monitor's records move to SQLite (#1340: only the store behind `Store`/`JobBook`).
5. The cost of a look with many jobs and the `systemctl show` output on the pinned systemd: measured in the monitor step.
6. Not tested on hardware yet.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- ADR 0041, still Proposed although the daemon exists. **Decided:** Accept it (see the status note).
- How does the boundary scan tell Hobnix's own sockets from another service's? **Decided:** A socket is Hobnix's own when its path is under /run/hobnixd/. The legacy web-serve socket counts as another service's.

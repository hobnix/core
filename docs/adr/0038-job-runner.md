# 0038: The job runner: the core starts its jobs, with locks, passwords, stop and failure rules

Status: Proposed. It becomes Accepted when the owner merges it.
Issue: hobnix/core#1339. Related: ADR 0004, 0005, 0018, 0033 (core and daemon), 0034 (job system), 0035 (no exceptions), 0036 (operations and system
access); hobnix/core#1340 (job records in the database).

Nothing here is built. Not tested on hardware yet.

How to read the Decision: the rules **JR1 to JR8** are the owner's answers of 2026-11-29
([comment on #1339](https://github.com/hobnix/core/issues/1339#issuecomment-7248580103)). The list **Proposed** was not part of those questions:
the owner decides each line at the merge. A line that is still in the list when the record is merged is accepted with it. The questions behind the
answers came from a design written by an agent from the code; nothing was built or run.

## Context

What is true today, checked on `develop` (commit 245e1e35) on 2026-11-29, by reading the code. Nothing was run.

**Starting a job**

- `hs_job` (`scripts/lib/job.sh`) starts a transient unit `hs-job-<slug>-<HHMMSS>` with `systemd-run`. A caller in the core starts a job through bash
  (`rust/hobnix-core/src/system/scripts.rs`, `start_job`, which runs `scripts/lib/job-start.sh`). `scripts/web-serve.py` and the job records have no
  request id (searched for "request id" and "idempotency").
- **A record that cannot be written stops nothing.** When `hs_job_record new` fails, `hs_job` throws the message away and starts the job without a
  record. In the unit, `run` and `finish` are followed by `|| true`, and so are `hs_job_step` and `hs_job_progress`. `hs_job_cancelled` answers "not
  cancelled" when it cannot read the record. `jobs-change.sh` stops the unit also when it cannot find or mark the record. Without a record, the unit
  itself writes the event `job.failed`.

**How the repair actions start**

| Action | Through `hs_job`? |
|---|---|
| unlock (`scripts/unlock.sh`) | No, on no path. The web runs `hs sys unlock stdin` in a transient unit of its own (`systemd-run --pipe --wait` in `web-serve.py`), without a job record. At boot a service runs it. |
| `hs disk <member> recover` (`disk-recover.sh`) | Yes. `recover-finish` runs in the caller. |
| `hs storage incident replace`, `pause`, `resume` | The script does not call it. `replace` goes on to `disk-replace.sh` and `manage-pool.sh`, which offers a job at a terminal for a SnapRAID pool and else runs in the caller. |
| `hs apps` clean-up after a failed install (`apps-recover.sh`) | The start of `cleanup` yes. |
| `hs update`, `hs rebuild` | From the web yes (`system-change.sh`). At a terminal the dispatcher offers a job (rows with the flag `long`, `long_guard` in `scripts/lib/hs.sh`); a "no", `--foreground` or no terminal runs them in the caller. The rows `system update` and `system rebuild` have no `long` flag and run in the caller. |
| `hs system rollback` | From the web yes. At a terminal no (`system.sh`). |
| `hs cleanup` (`cleanup.sh`) | No. It only reports and changes nothing. |
| `hs share cleanup` | No. It takes `/run/hs-bulk.lock` itself. |
| `hs system gc` (frees space) | From the web yes. At a terminal no. The timer service runs `system.sh gc 30 --yes` without it. |
| `hs jobs reconcile` and `hs-job-reconcile.service` | No (`job-reconcile.sh`). |

**Stopping a job**

- Three paths stop a unit. `hs sys jobs start stop` (`jobs-change.sh`) marks the record `cancelled` **first**, then runs `systemctl stop`, and takes
  the mark back (`uncancel`) when that fails. A unit whose name matches a list in the script (`hs-job-pool-*`, `hs-job-system-sync-*`,
  `hs-job-system-scrub-*`, `hs-bulk-sync.service`, `hs-bulk-scrub.service`, `hs-job-backup-init*`, `hs-job-share-purge-*`) needs the typed word
  `stop`. `hs job stop` and the row `sys jobs stop` (`jobs.sh`) run `systemctl stop` only: no check and no mark.
- `recipe-orchestrate.sh` marks its own record `cancelled` while it still runs, when a question got no answer in time.
- Four scripts poll `hs_job_cancelled`, which reads the state `cancelled`, to stop themselves: `iso-change.sh`, `lib/ask.sh`,
  `recipe-orchestrate.sh` and `testlab.sh`.
- `power.sh` refuses `hs shutdown` and `hs reboot` while the bulk lock is held, any unit `hs-job-*` is active, or one of a fixed list of backup,
  self-test, clean-up, sync, scrub and mover services runs. `--force` goes ahead, and the refusal names it. `system-change.sh` refuses a reboot or
  shutdown from the web on the same findings. A search of `update.sh` and `rebuild.sh` found no check for running jobs.

**Locks**

- Eleven scripts source `scripts/lib/bulklock.sh` (`bulk-sync.sh`, `cache-mover.sh`, `disk-detach.sh`, `disk-move.sh`, `disk-recover.sh`, `fm.sh`,
  `health-ack.sh`, `health-change.sh`, `health-check.sh`, `manage-pool.sh`, `power.sh`). `share-cleanup.sh`, `manage-shares.sh` and a path of
  `cache-mover.sh` open the lock file themselves. ADR 0034 says twelve scripts source it.
- `manage-pool.sh` takes the bulk lock in the place read for this record only for a SnapRAID pool. No ZFS pool change was found taking it.
- Nothing writes **who** holds the lock. A pool change leaves an empty marker (`/run/hs-bulk.admin`).
- `bulk_lock_job` (timer jobs): when a pool change holds the lock it ends at once with exit 0; for another holder it waits 1800 seconds and then ends
  with exit 1, a failure.

**Passwords**

- A shell job gets the path of a root-only file under `/run/hs` (`HS_DISK_PASSPHRASE_FILE`, `HS_UNRAID_PASSPHRASE_FILE`; `user-change.sh` passes
  the path as an argument). `lib/crypt.sh` and `manage-pool.sh` delete the file when they read it; the starter removes it when the start fails.

**Records, versions and pushes**

- **A rewrite drops keys the writer does not know at the top level of a record.** `scripts/job-record.py` writes only the keys in `FIELDS`. The Rust
  `Record` (`jobs/record.rs`) keeps unknown keys inside `step`, `progress`, `error`, `cancel` (and others with an `extra` field), but has no such
  field at the top level. Both hold for `v0.14.1` too (`job-record.py`, and `Record` in `rust/hobnix-core/src/jobs.rs`). Read, not tried.
- Record files have mode 0644: every local account can read them.
- Every `hs_job` unit sends a push through `notify.sh` when it ends well (not when `skipped`), and `OnFailure=hs-notify-failure@` runs when it fails.
  Which of these arrive depends on the notification settings.

## Decision

Each rule names how it is checked. A test named here is written by the change that builds the rule.

### The owner's answers (2026-11-29)

1. **JR1. This record, and today's files first.** The job runner is recorded in this short design record. The job code starts on today's job files,
   behind one layer that is swapped for the database later (#1340). (Tests of the runner go through the layer; review: no other runner code reads or
   writes a job file.)
2. **JR2. The core starts its job.** For a core job, the core starts the background service itself. Shell jobs keep working as they do now. New jobs
   get a new name pattern, and the job list shows both kinds. (Test with a fake systemd: the start of a core change asks systemd for the unit and runs
   no script; a test of the job list with a record of each kind.)
3. **JR3. Locks.** The shared storage lock stays for pools and disks, shared with the shell scripts, and there is one lock per item (for example one
   container). A refusal names the job in the way. (Tests: the lock of `bulklock.sh` and the core's exclude each other, both ways; two changes of
   one item exclude each other; the refusal text holds the name of the holding job. See open point 3 for a holder that has no job.)
4. **JR4. Passwords.** A password reaches a job by a private handover by systemd. A root-only file in memory is removed right after the job starts,
   also when the start fails. After a reboot the job asks for the password again. How the handover behaves is tested before code uses it.
   Unencrypted swap can still bring memory to disk. (Tests as root or in the VM before the first use; then tests that the file is gone after a good
   and after a failed start.)
5. **JR5. Stop.** A job that can stop only at a safe point waits for it. A job that can never stop is refused with the reason. There is no force
   stop. Every job, old ones included, shows as cancelled only after it has really stopped. (A test with a fake cancel per class, ADR 0036 OP11; for
   shell jobs, a test per path that writes `cancelled`: the record does not say it while the unit is active.)
6. **JR6. Update, rebuild, reboot.** `hs update`, `hs rebuild` and `hs reboot` refuse while a job that is unsafe to stop is running, and name it.
   Reboots from outside Hobnix (power button and the like) are not blocked. (A test per command with such a job running.) See open point 2.
7. **JR7. The job status cannot be saved.** Normal changes are then refused, for shell jobs too. Repair actions still run and write to the system
   log: unlock, recovery, update, rebuild, rollback and cleanup. (Tests with a job directory that cannot be written: a normal change of the core and
   one of a shell job start nothing; each repair action starts and its log line is there.) Which commands these six words mean: Proposed 24.
8. **JR8. Push for a failed quick job.** A push is sent only when the person who started the job has no web page or terminal open when it ends.
   (A test with and without an open page or terminal.) See open point 5.

### Proposed, the owner decides at the merge

None of these is in the owner's answers. Each is checked by a test of the change that builds it, unless the line says otherwise. "You" is the person
who uses the server.

**Locks**

1. The shared storage lock is `/run/hs-bulk.lock` and a lock per item is a file `/run/hs/lock/<kind>/<name>` made from the resource id (ADR 0036
   OP5), so you can change two containers at the same time.
2. A change of a pool or of a disk takes the shared lock and the pool's own file, a disk takes the file of its pool and has one of its own only when
   it is in no pool, so a change of one disk blocks every other change of its pool.
3. The core takes the shared lock for ZFS pools too, which no ZFS pool change was found to do today, so while one pool or disk change of the core
   runs, you cannot start another one, also on another pool.
4. A job takes the shared lock first and then the item locks sorted by their id, and when one is refused it gives back those it has, so you never see
   two jobs waiting for each other.
5. The job process holds the locks as kernel file locks (`flock`), so after a crash you have no lock to remove by hand.
6. The other lock files stay with their scripts until those commands move to the core, and shell scripts do not take the new item locks until then, so
   until then a shell command and a core job can still change the same item at the same time.
7. Whoever holds the shared lock, the shell functions included, writes the name of its job into a note beside the lock, which is how a refusal can
   tell you which shell job is in the way.
8. A person's change is refused at once, while a timer job waits as long as it does today and then ends `skipped`, so where a sync that waited 30
   minutes shows as failed today, you will see it as skipped without a failure push.
9. There is no general queue, so you start a refused change again yourself.

**Starting a job**

10. A core job's unit is named `hs-job-<job id>` and runs `hobnix job run <id>`, so you see longer unit names that still begin with `hs-job-`, which
    the stop and reboot checks of today look for.
11. The unit reads the checked input and the plan from the job record, which keeps mode 0644 and never holds a secret, so every local account on the
    server can read what a job was asked to do.
12. A repeated request id returns the same job (ADR 0036 OP9) for 24 hours, the web sends one id per click and the same id with another input is
    refused, so a double click or a retry within a day starts nothing twice.

**Passwords**

13. The handover of JR4 is systemd's `LoadCredential=`, not `SetCredential=` (which puts the value into the unit's properties and the start call), and
    you notice no difference.
14. The password is never written to a log either (arguments, environment and records are covered by ADR 0036 SA6 and ADR 0004 rule 7), so you never
    find it in the journal or in a job's saved output.
15. JR4 applies to core jobs, and a shell job keeps its file under `/run/hs` until its command moves, so for those the file stays until the job reads
    it, and until the next reboot when the job dies before that.
16. A job whose password was lost in a reboot ends as `interrupted` and nothing starts it again by itself, so you start it again and type the
    password then.

**Stop**

17. A shell job has no declared stop class and keeps today's stop until its command moves, the typed word `stop` for the units on the list in
    `jobs-change.sh` included, so you can still stop a shell pool change half way, which for these jobs is not the "no force stop" of JR5.
18. A cancel is stored as a request while the record keeps its state, and the scripts that poll `hs_job_cancelled` read the request, so after you
    press stop the job shows as running, with the request, until it has ended.
19. `hs job stop` and `sys jobs stop` apply the same checks and write the same record as the stop from the web, so there you can now be refused or
    asked for the word.

**Update, rebuild, reboot**

20. "Unsafe to stop" means a core job in a step declared `at-safe-point` or `never`, and a shell job whose unit is on the list in `jobs-change.sh`, so
    an update is refused during a pool change, sync or scrub and not during a shell job outside that list.
21. `hs reboot` also keeps today's wider refusal (any `hs-job-*` unit, the bulk lock and the listed services), so a reboot is refused in more cases
    than an update or a rebuild.
22. `hs shutdown` and `hs system rollback` refuse like the three commands of JR6, so you cannot switch off or roll back past an unsafe job from
    Hobnix.
23. These refusals look at running units and held locks and not only at job records, so they also work when the job status cannot be saved.

**When the job status cannot be saved**

24. The six words of JR7 mean `hs unlock`; `hs disk <member> recover` and `recover-finish`, the actions of `hs storage incident` and the `hs apps`
    clean-up after a failed install; `hs update` and `hs system update`; `hs rebuild` and `hs system rebuild`; `hs system rollback` only (not the
    rollback of a share, an instance or a package); and `hs system gc`, because `hs cleanup` only reports, so `hs share cleanup` is refused like any
    normal change.
25. Reconcile (`hs jobs reconcile` and the service at boot) runs as a repair action too, so after a reboot it still tries to mark interrupted jobs
    and tells the system log what it could not write.
26. `hs reboot` and `hs shutdown` run as repair actions too, with the refusals above, so you can restart a server whose disk is full.
27. The refusal applies when a job starts, and a running job is not stopped because a later write of its status fails, so such a job finishes while
    the job list can show old information.

**Time limits and questions**

28. Each operation keeps to its declared time limit or quiet time (ADR 0036 OP3), but a long quiet time alone never kills storage work, so a slow
    disk job is not stopped because it says nothing for a while.
29. A job does not wait for your answer while it holds a storage lock and asks as much as it can in the plan, so you answer most questions before the
    start and a waiting job does not block other disk work.

**Notifications**

30. An operation counts as quick unless it declares a push on success (ADR 0036 OP3), so a quick job that ends well sends you no push and a long one
    does when its operation asks for it.
31. A scheduled or destructive job that fails always sends a push, also when it is quick and you have the page open, which goes before JR8.
32. A job that needs your input is shown on the page and pushed, so you learn that it waits.
33. JR8 and lines 30 to 32 apply to core jobs, and a shell job keeps today's pushes until its command moves, so a failed shell job still sends a push
    while you watch it.

### What this covers of the Planned items of ADR 0034

"JR" is a rule above, "P1" to "P33" are the lines of the Proposed list (not the plan steps P0 to P8), "OP" and "SA" are accepted rules of ADR 0036. **No item is confirmed as a whole by the owner's
answers alone.** A part marked P is covered only if that line stays at the merge. A part marked open stays Planned in ADR 0034.

| Item | Part | Covered by |
|---|---|---|
| 9 Path of a change | The front end passes the request to the core (to the daemon later, until then a `sys` row) | open |
| | The core writes the record and asks systemd for the unit; the caller gets the job id at once | JR2 (the core starts it); record and id: OP9 |
| | The job saves state and events, then pokes the daemon; a periodic look catches a lost poke | open |
| | Job state and app state are separate; no order between the job's and a watcher's report | open |
| | The job monitor follows systemd, corrects a dead job's record, reloads after a daemon restart | open |
| | The job code does record and `job.*` events for every operation | open (ADR 0005 rule 9 stays; the part is not answered) |
| | Refresh signals after success, failure and cancel; reconcile after a crash or reboot | OP5, OP12; reconcile when records cannot be written: P25 |
| | Scheduled work that changes something is a job; routine health reads are not | open (OP6 knows a system requester; the rule is not stated) |
| 10 Locks | Each operation declares what it reads and needs to itself | OP5 |
| | A lock on a pool covers its disks | P2 |
| | The job process holds `flock`s, so a crash frees them | P5 |
| | Rust and bash use the same lock files while both exist | JR3 for the shared storage lock. Not met for the new item locks: P6 leaves shell scripts without them. The other files: P6, open point 7 |
| | All at once or one fixed order | OP5 (targets sorted); shared lock first: P4 |
| | A conflict is refused and names the job in the way | JR3; a shell holder: P7, open point 3 |
| | A scheduled job may wait or end `skipped` | P8 |
| | No general queue yet | P9 |
| | No update or reboot beside a job that cannot safely be interrupted | JR6 (also names rebuild; reboots from outside are not blocked); P20 to P23; open point 2 |
| 11 Passwords | A root-only file in memory, handed over by systemd, the original removed | JR4; the mechanism `LoadCredential`: P13; shell jobs: P15 |
| | Never in argv or the environment; never in a record | SA6; ADR 0004 rule 7 |
| | Never in a log | P14 |
| | Answers to questions take the same care (ADR 0018 rules 7 and 10) | ADR 0018 rules 7 and 10, accepted and unchanged; JR4 decides nothing new for answers |
| | Lost in a reboot: asked again | JR4; the job is `interrupted`: P16 |
| 12 Cancel | Each operation or phase declares now, at a safe point or never | OP3, OP11; JR5; shell jobs have no declaration: P17 |
| | Not guessed from the unit name | core operations: OP3; shell jobs: open point 4 |
| | A cancel is a request; `cancelled` only after the job stopped | JR5, OP11; how the request is stored: P18 |
| | No promise of automatic rollback | OP11 |
| 13 Notifications | A quick job a person started: result in the page or CLI, no push | failure: JR8 (a push when nothing is open); success: P30; the result in the page or CLI: open |
| | A long job that succeeds: push when the operation turns it on | P30 (OP3 has the field) |
| | A scheduled or destructive job that fails: push | P31 |
| | A job that needs input: shown and pushed | P32 |
| | Questions keep ADR 0018 | ADR 0018 stays as accepted |
| | No waiting for input while holding a storage lock | P29 |
| 14 Failure and upgrade | The previous release works with the new database format and socket messages | open (open point 1) |
| | Update and rollback tested while a job of the old version runs | open |
| | Database failure (full, damaged, locked): normal changes refused | JR7 when the job status cannot be saved; P27. A database failure that still lets the status be saved: open |
| | A named list of repair operations runs and logs to the journal | JR7; the commands: P24; more actions: P25, P26 |
| | `hs-notify-failure@` does not need the daemon; the daemon is watched | open |
| | A request id; a double click or retry gets the same job | OP9; window and sender: P12 |
| | An interrupted job says how to inspect; a destructive step is never repeated by itself | OP12 |
| | Each operation has a time limit or a progress rule | OP3 |
| | A long quiet time alone never kills storage work | P28 |

Even with every Proposed line, items 9, 12, 13 and 14 keep parts marked open, and
in item 10 the shared use of lock files by Rust and bash is not
met for the new item locks (P6). Item 11 has no open part only with P13 to P16.

## What changes in older records on acceptance

The text of these records is not edited. While this record is proposed, ADR 0004, 0034 and 0036 only say in their Status line that it is.

| Record | Change on acceptance |
|---|---|
| 0004 The job record | Decision 2: new jobs of the core get another unit name pattern (JR2; the pattern is P10); shell jobs keep the old one. The Consequences line "the record says cancelled before the unit is stopped" is reversed (JR5). The file format stays behind the layer of JR1 until #1340. |
| 0034 The job system | Open point 1 is answered by JR8. Open point 2 is answered by JR7, with the commands in P24. Open point 7 is answered for the shared lock by JR3 and for the rest by P1 to P4 and P6. Open point 4 stays open until the tests of JR4 have run. The Planned items: the table above. |
| 0036 Operations and system access | OP5 and open point 4 ("which lock files the core owns"): JR3, P1 to P4 and P6. No rule changes. |

## Consequences

- Easier: the runner can be built on today's files before #1340; a core change has one place for facts, locks, cancel and record; a full or damaged
  disk has a written behaviour instead of a job without a record.
- Harder: two kinds of job exist side by side; some jobs cannot be stopped from the page any more; with JR7, a server whose job directory cannot be
  written refuses every normal change that is a job; the cancel pollers, the three stop paths and `recipe-orchestrate.sh` change with JR5; `hs_job`
  stops being best effort, and every repair action, on each of its start paths, has to be told apart from a normal change.
- Follow-up: the pull requests of #1339; the tests of JR4 before the first password; hardware test steps in the tracker.

## Open points

Where a rule collides with the work, ADR 0035 allows no exception: the owner decides on the rule, the order or the scope.

1. **Previous release and new record keys.** The runner needs new keys (stored plan, targets, request id, cancel request, what to do after an
   interruption). Both record writers, also those of `v0.14.1`, drop top-level keys they do not know when they rewrite a record (Context). So Planned
   14 "at least the previous release works with the new format" does not hold for such a rewrite. Not tried by running it. Before a new key is
   shipped, the owner decides what the rule asks for, or in which order the writers change.
2. **`hs reboot --force` and `hs shutdown --force`** go past today's refusal, and the refusal text offers it. JR6 says these commands refuse (it names
   reboot), JR5 says there is no force stop, and ADR 0035 item 5 allows no manual override. Whether `--force` stays, goes or is narrowed is not
   answered.
3. **A holder without a job.** A shell change run in a terminal can hold the shared lock and has no job and no record, so JR3 "names the job in the
   way" has no job to name. P7 covers shell jobs only.
4. **The list of unit names in `jobs-change.sh`** stays a second rule beside the declarations while shell jobs exist (P17, P20), and new unit names
   (JR2) do not match it by operation. When it goes is not decided.
5. **What "has a web page or terminal open" means** (JR8) and how the core learns it is not decided and was not looked up. It also does not say
   anything about a failed job that is long and neither scheduled nor destructive.
6. **Changes that are not jobs.** Many shell changes run in the caller without `hs_job` (see the table in Context; also `token-change.sh`, ADR 0034).
   Whether JR7 refuses them, where there is no job status to save, is not answered.
7. **The other lock files** under `scripts/` and the fixed order that includes them are decided when their commands move to the core (P6). Whether any
   run holds two of them at once was not traced.
8. **Not checked:** how the pinned systemd handles `LoadCredential` (whether the unit keeps its copy after the original is removed, cleanup after a
   failed start; JR4 tests it first); whether servers have swap; whether a transient unit survives `nixos-rebuild switch`; the cost of one unit per
   quick change; `jobs-answer.sh` and the web's job code; whether a ZFS pool change takes the bulk lock on a path not read here.
9. Not tested on hardware yet.

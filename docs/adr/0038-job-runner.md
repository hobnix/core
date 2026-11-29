# 0038: The job runner: the core starts its jobs, with locks, passwords, stop and failure rules

Status: Proposed. It becomes Accepted when the owner merges it.
Issue: hobnix/core#1339. Related: ADR 0004, 0005, 0018, 0033 (core and daemon), 0034 (job system), 0035 (no exceptions), 0036 (operations and system
access); hobnix/core#1340 (job records in the database).

Nothing here is built. Not tested on hardware yet.

How to read the Decision: every rule names its source. **A1 to A8** are the owner's answers of 2026-11-29
([first comment on #1339](https://github.com/hobnix/core/issues/1339#issuecomment-7248580103)). **B1 to B8** are the owner's answers of the same day
on the open points of the first draft ([second comment](https://github.com/hobnix/core/issues/1339#issuecomment-7249187537)). Rules marked **B8**
are details that the first draft proposed: the owner accepted them as written with the second comment (where such a line named another rule or
line, it gives the number that one has here). **C1 to C3** are the owner's answers on the first change
([third comment](https://github.com/hobnix/core/issues/1339#issuecomment-7253551286)). The questions behind the first answers came from a design
written by an agent from the code; nothing was built or run.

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
- `bulk_lock_job` (the timer jobs sync and scrub, through `bulk-sync.sh`): when a pool change holds the lock it ends at once with exit 0; for
  another holder it waits 1800 seconds and then ends with exit 1, a failure, and their units push on a failure. The cache mover run by its timer
  differs: it ends at once with exit 0 whenever the lock is held, whoever holds it (`cache-mover.sh`).
- A person's change waits before it gives up: 60 seconds with `bulk_lock_admin`, 600 seconds in `manage-shares.sh` and `share-cleanup.sh`.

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

**Another file in the jobs directory** (today's code and `v0.14.1`; read, not tried)

- Both record writers set the directory to mode 0755 when they make a record, so every local account can list the file names. No tmpfiles rule for
  the directory was found. A file's own mode and owner are what the program that makes it sets.
- Besides `<id>.json` the code makes `<id>.lock`, `<id>.step.stamp`, `<id>.progress.stamp`, temporary files `<id>.json.<pid>.tmp` (today also
  `<id>.json.<pid>.new.tmp`), and for the code of a refusal `.code.<six characters>`, which becomes `<id>.code`.
- **Listing and reading:** the places found that list the directory (`job-record.py`, `job-records.py`, the Rust job store, `apps-change.sh`,
  `apps-recover.sh`) take only names that end in `.json`. A file with another ending is not listed as a record. One that ends in `.json` would be
  taken for a record.
- **Writing:** a finished or reconciled job's lock and stamp files are removed by name. No code was found that rewrites or changes the mode of a file
  with another name.
- **Retention:** `job-record.py` and the Rust store, today's and `v0.14.1`, run it when a new record is made. A record they remove takes every file
  whose name begins with `<id>.` along; the record of an active job stays. No other cleanup of the directory was found, so a file whose name does
  not begin with a record's id and a dot is not removed with it.
- **Backup:** `host_files` in `backup.sh` (the same in `v0.14.1`) puts all of `/var/lib/hs` into the host backup; its only excludes are the disk
  mounts. So another file in the jobs directory is in the backup, the off-site one too where it holds the host files. Whether a restore keeps its
  mode and owner was not checked.

## Decision

Each rule names how it is checked. A test named here is written by the change that builds the rule. "You" is the person who uses the server. A
**core job** is a job that the core starts for one of its operations (JR2); a **shell job** is one that `hs_job` starts.

### Record and start

1. **JR1. This record, and today's files first** (A1). The job runner is recorded in this short design record. The job code starts on today's job
   files, behind one layer that is swapped for the database later (#1340). (Tests of the runner go through the layer; review: no other runner code
   reads or writes a job file.)
2. **JR2. The core starts its job** (A2). For a core job, the core starts the background service itself. Shell jobs keep working as they do now. New
   jobs get a new name pattern, and the job list shows both kinds. (Test with a fake systemd: the start of a core change asks systemd for the unit
   and runs no script; a test of the job list with a record of each kind.)
3. **JR3. Unit name** (B8). A core job's unit is named `hs-job-<job id>` and runs `hobnix job run <id>`, so you see longer unit names that still
   begin with `hs-job-`, which the stop and reboot checks of today look for. (Test of the name and the command the fake systemd is asked for.)
4. **JR4. New job details in a file only root can read** (B1). New job details are kept in a separate file that only root can read, never passwords.
   The old record stays as it is. That old code (0.14.1) leaves this file alone is tested before the file is used. So the unit of JR3 reads what the
   job was asked to do from this file, and the record gets no new key. If the file lies in the jobs directory, what the code does today (Context)
   sets these conditions: its name, and that of a temporary file for it, does not end in `.json`, is none of the names listed there, and begins with
   `<id>.`, which is what lets retention remove it with its record. (Before first use, with the code of `v0.14.1` on a record that has such a file:
   listing the jobs does not show it as a job; every write of the record, a stop and reconcile leave its content, owner and mode unchanged;
   retention keeps it while the record stays and removes it together with the record. Then tests: it is owned by root with a mode that lets no
   other account read it, also while it is being written; it holds no password; the keys of the record are those of before. For a place outside the
   jobs directory, the change also shows what removes the file when either version removes its record.)
5. **JR5. Request id** (B8). A repeated request id returns the same job (ADR 0036 OP9) for 24 hours, the web sends one id per click and the same id
   with another input is refused, so a double click or a retry within a day starts nothing twice. (A test per case, with a fake clock.)

### Locks

6. **JR6. A shared lock and a lock per item** (A3). The shared storage lock stays for pools and disks, shared with the shell scripts, and there is
   one lock per item (for example one container). A refusal names the job in the way. (Tests: the lock of `bulklock.sh` and the core's exclude each
   other, both ways; two changes of one item exclude each other; the refusal text holds the name of the holding job. See open point 1 for a holder
   that has no job.)
7. **JR7. Lock files** (B8). The shared storage lock is `/run/hs-bulk.lock` and a lock per item is a file `/run/hs/lock/<kind>/<name>` made from the
   resource id (ADR 0036 OP5), so you can change two containers at the same time. (Test of the paths; two items of one kind do not block each
   other.)
8. **JR8. Pools and disks** (B8). A change of a pool or of a disk takes the shared lock and the pool's own file, a disk takes the file of its pool
   and has one of its own only when it is in no pool, so a change of one disk blocks every other change of its pool. (A test per case.)
9. **JR9. ZFS pools** (B8). The core takes the shared lock for ZFS pools too, which no ZFS pool change was found to do today, so while one pool or
   disk change of the core runs, you cannot start another one, also on another pool. (A test with two ZFS pools.) With JR12, the old commands that
   change a ZFS pool use the same locks before the core changes one.
10. **JR10. One order** (B8). A job takes the shared lock first and then the item locks sorted by their id, and when one is refused it gives back
    those it has, so you never see two jobs waiting for each other. (Test of the order and of the release.)
11. **JR11. Kernel locks** (B8). The job process holds the locks as kernel file locks (`flock`), so after a crash you have no lock to remove by hand.
    (A test that kills the holder.)
12. **JR12. No gap** (B6). A core change for one kind of item ships only after every old command that changes that kind uses the same lock. (The
    change that ships the first core change of a kind names every old command that changes the kind, and for each a test shows that it and the core
    exclude each other; review that none is missing.)
13. **JR13. Who holds the shared lock** (B8). Whoever holds the shared lock, the shell functions included, writes the name of its job into a note
    beside the lock, which is how a refusal can tell you which shell job is in the way. (Test: a shell job holds the lock and the core's refusal
    names it.)
14. **JR14. A scheduled job that cannot get a lock** (B7). As today: it skips quietly during a pool change; if something else holds the lock for 30
    minutes, it fails and notifies. (A test per case. The cache mover does something else today: open point 3.)
15. **JR15. No queue** (B8). There is no general queue, so you start a refused change again yourself. (Review.)

### Passwords

16. **JR16. Handover** (A4). A password reaches a job by a private handover by systemd. A root-only file in memory is removed right after the job
    starts, also when the start fails. After a reboot the job asks for the password again. How the handover behaves is tested before code uses it.
    Unencrypted swap can still bring memory to disk. (Tests as root or in the VM before the first use; then tests that the file is gone after a good
    and after a failed start.)
17. **JR17. `LoadCredential=`** (B8). The handover of JR16 is systemd's `LoadCredential=`, not `SetCredential=` (which puts the value into the
    unit's properties and the start call), and you notice no difference. (Test of what the fake systemd is asked for.)
18. **JR18. Never in a log** (B8). The password is never written to a log either (arguments, environment and records are covered by ADR 0036 SA6 and
    ADR 0004 rule 7), so you never find it in the journal or in a job's saved output. (A test that searches the output and the journal of a test
    job.)
19. **JR19. Core jobs only** (B8). JR16 applies to core jobs, and a shell job keeps its file under `/run/hs` until its command moves, so for those
    the file stays until the job reads it, and until the next reboot when the job dies before that. (Review; the tests of the shell commands stay.)
20. **JR20. A lost password** (B8). A job whose password was lost in a reboot ends as `interrupted` and nothing starts it again by itself, so you
    start it again and type the password then. (A reconcile test.)

### Stop

21. **JR21. Stop** (A5). For a core job: a job that can stop only at a safe point waits for it, a job that can never stop is refused with the
    reason, and there is no force stop. For old shell jobs, JR22 says what holds. Every job, old ones included, shows as cancelled only after it has
    really stopped. (A test with a fake cancel per class, ADR 0036 OP11; for shell jobs, a test per path that writes `cancelled`: the record does
    not say it while the unit is active.)
22. **JR22. Old shell jobs until they move** (B3, B8). A risky one can still be stopped halfway, but the web page and both terminal commands all ask
    for the typed word `stop`. A shell job has no declared stop class and keeps today's stop until its command moves, the typed word `stop` for the
    units on the list in `jobs-change.sh` included. `hs job stop` and `sys jobs stop` apply the same checks and write the same record as the stop
    from the web, so there you can now be refused or asked for the word. (The same tests for all three paths: a listed unit is not stopped without
    the word.)
23. **JR23. A cancel is a request** (B8). A cancel is stored as a request while the record keeps its state, and the scripts that poll
    `hs_job_cancelled` read the request, so after you press stop the job shows as running, with the request, until it has ended. With JR4 the
    record gets no new key for it. (A test per polling script.)

### Update, rebuild, rollback, reboot, shutdown

24. **JR24. What running jobs block** (A6, B4, B8). `hs update`, `hs rebuild` and `hs system rollback` refuse while a job that is unsafe to stop is
    running, and name it. "Unsafe to stop" means a core job in a step that must not be cut off (declared `at-safe-point` or `never`), and a shell
    job whose unit is on the risky list in `jobs-change.sh`, so an update is refused during a pool change, sync or scrub and not during a shell job
    outside that list. `hs reboot` and `hs shutdown` refuse too and keep today's wider check (any `hs-job-*` unit, the bulk lock and the listed
    services), so they are refused in more cases than an update. So you cannot use Hobnix to switch off or roll back past an unsafe job. Reboots from
    outside Hobnix (power button and the like) are not blocked. (A test per command with an unsafe job running; for reboot and shutdown also one per
    part of the wider check.)
25. **JR25. No `--force`** (B2). `hs reboot --force` and `hs shutdown --force` are removed. In an emergency the power button or `systemctl reboot`
    still works, because Hobnix does not block them. (Test: both commands refuse the option, and no refusal text offers it.)
26. **JR26. What the refusals look at** (B8). The refusals of JR24 look at running units and held locks and not only at job records, so they also
    work when the job status cannot be saved. (A test of JR24 with no readable record; see open point 6 for the step of a core job.)

### The job status cannot be saved

27. **JR27. Normal changes are refused** (A7). When the job status cannot be saved, normal changes are refused, for shell jobs too. Repair actions
    still run and write to the system log. (Tests with a job directory that cannot be written: a normal change of the core and one of a shell job
    start nothing; each repair action of JR28 starts and its log line is there.)
28. **JR28. The repair actions** (B5, B8). They are:
    - unlock (`hs unlock`);
    - disk recovery (`hs disk <member> recover` and `recover-finish`), the actions of `hs storage incident`, and the `hs apps` clean-up after a
      failed install;
    - update (`hs update`, `hs system update`) and rebuild (`hs rebuild`, `hs system rebuild`);
    - system rollback (`hs system rollback` only, not the rollback of a share, an instance or a package);
    - freeing system space (`hs system gc`, because `hs cleanup` only reports, so `hs share cleanup` is refused like any normal change);
    - reconcile (`hs jobs reconcile` and the service at boot), so after a reboot it still tries to mark interrupted jobs and tells the system log
      what it could not write;
    - `hs reboot` and `hs shutdown`, still blocked by unsafe jobs (JR24), so you can restart a server whose disk is full.

    (The tests of JR27 go over this list, on each way an action starts.)
29. **JR29. Only the start is refused** (B8). The refusal applies when a job starts, and a running job is not stopped because a later write of its
    status fails, so such a job finishes while the job list can show old information. (A test that makes a later write fail.)

### Time limits and questions

30. **JR30. Quiet storage work** (B8). Each operation keeps to its declared time limit or quiet time (ADR 0036 OP3), but a long quiet time alone
    never kills storage work, so a slow disk job is not stopped because it says nothing for a while. (A test with a fake clock.)
31. **JR31. No waiting with a storage lock** (B8). A job does not wait for your answer while it holds a storage lock and asks as much as it can in
    the plan, so you answer most questions before the start and a waiting job does not block other disk work. (A test that a question while a
    storage lock is held is an error; review of the plans.)

### Notifications

32. **JR32. A failed quick job** (A8). A push for a failed quick job is sent only when the person who started it has no web page or terminal open
    when it ends. Which jobs this covers: JR34 and JR36. (A test with and without an open page or terminal. See open point 7.)
33. **JR33. Quick and long** (B8). An operation counts as quick unless it declares a push on success (ADR 0036 OP3), so a quick job that ends well
    sends you no push and a long one does when its operation asks for it. (A test per case.)
34. **JR34. Scheduled and destructive failures** (B8). A scheduled or destructive job that fails always sends a push, also when it is quick and you
    have the page open, which goes before JR32. (A test per case with an open page.)
35. **JR35. A job that needs input** (B8). A job that needs your input is shown on the page and pushed, so you learn that it waits. (Test.)
36. **JR36. Core jobs only** (B8). JR32 to JR35 apply to core jobs, and a shell job keeps today's pushes until its command moves, so a failed shell
    job still sends a push while you watch it. (Test: the pushes of `hs_job` are unchanged.)

### The first real change: instance start and stop

37. **JR37. Start and stop first** (C1). The first real change for the Rust job runner is instance start and stop. Tests of today's behaviour and a
    per-instance lock in the old scripts come before the Rust part. (Review of the order of the pull requests: those tests pass on the old scripts,
    and the lock is in them, before the Rust change is merged.)
38. **JR38. The instance lock covers every change** (C2, with B6, JR12). The lock of an instance covers every change to it, not only the run state:
    settings, devices and shared folders, snapshots, create, delete, restore, pause, start and stop. The Rust change ships only after every old
    command that changes an instance takes this lock. (The lock spec establishes the list of these commands; for each, a test shows that it and the
    core exclude each other; review that none is missing.)

    **The list is not complete.** The third comment names, as found so far: `manage-ct.sh`, `recipes/_lib.sh`, `create-share.sh`,
    `share-delete.sh`, `storage-incident.sh` (pause and resume), `mac.sh`, `manage-shares.sh` and `share-cache.sh`. The lock spec has to establish
    the whole list.
39. **JR39. Recipes go through core helpers** (C3). Recipes (hobnix/recipes) change instances only through helpers the core provides, and a check in
    the recipes repository refuses direct commands. The Rust change takes over only after the updated recipes are released. (The check in
    hobnix/recipes, with a test that it refuses a direct command; review that the release is out before the Rust change takes over. By ADR 0035 the
    check has no allow list.) The third comment counts, in a local copy of hobnix/recipes that may be behind, 24 direct `incus` changes in the
    `run.sh` of 9 recipes, 6 of them run-state changes in 5 recipes.

### What this covers of the Planned items of ADR 0034

"JR" is a rule above, "OP" and "SA" are accepted rules of ADR 0036. The JR rules count once this record is accepted. A part marked open stays
Planned in ADR 0034.

| Item | Part | Covered by |
|---|---|---|
| 9 Path of a change | The front end passes the request to the core (to the daemon later, until then a `sys` row) | open |
| | The core writes the record and asks systemd for the unit; the caller gets the job id at once | JR2; record and id: OP9 |
| | The job saves state and events, then pokes the daemon; a periodic look catches a lost poke | open |
| | Job state and app state are separate; no order between the job's and a watcher's report | open |
| | The job monitor follows systemd, corrects a dead job's record, reloads after a daemon restart | open |
| | The job code does record and `job.*` events for every operation | open (ADR 0005 rule 9 stays; the part is not answered) |
| | Refresh signals after success, failure and cancel; reconcile after a crash or reboot | OP5, OP12; reconcile when the status cannot be saved: JR28 |
| | Scheduled work that changes something is a job; routine health reads are not | open (OP6 knows a system requester; the rule is not stated) |
| 10 Locks | Each operation declares what it reads and needs to itself | OP5 |
| | A lock on a pool covers its disks | JR8 |
| | The job process holds `flock`s, so a crash frees them | JR11 |
| | Rust and bash use the same lock files while both exist | the shared storage lock: JR6, JR7; the locks of items: JR12, as a condition for shipping a core change of that kind; for instances JR38, JR39 (open point 9). Other lock files: open (open point 4) |
| | All at once or one fixed order | OP5 (targets sorted); JR10. For old commands that are no job: open (open point 2) |
| | A conflict is refused and names the job in the way | JR6, JR13. A holder without a job: open (open point 1) |
| | A scheduled job may wait or end `skipped` | JR14; the cache mover: open point 3 |
| | No general queue yet | JR15 |
| | No update or reboot beside a job that cannot safely be interrupted | JR24 to JR26, for what is started through Hobnix; reboots from outside are not blocked (JR24) |
| 11 Passwords | A root-only file in memory, handed over by systemd, the original removed | JR16, JR17; shell jobs once their command has moved: JR19 |
| | Never in argv or the environment; never in a record | SA6; ADR 0004 rule 7; not in the file of JR4 either |
| | Never in a log | JR18 |
| | Answers to questions take the same care (ADR 0018 rules 7 and 10) | ADR 0018 rules 7 and 10, accepted and unchanged |
| | Lost in a reboot: the job is interrupted and it is asked again | JR16, JR20 |
| 12 Cancel | Each operation or phase declares now, at a safe point or never | OP3, OP11; JR21; shell jobs have no declaration until they move: JR22 |
| | Not guessed from the unit name | core jobs: OP3. Shell jobs keep the list of unit names until their command moves (JR22, JR24) |
| | A cancel is a request; `cancelled` only after the job stopped | JR21, JR23, OP11 |
| | No promise of automatic rollback | OP11 |
| 13 Notifications | A quick job a person started: result in the page or CLI | open |
| | A quick job a person started: no push | success: JR33. A failure is pushed in the cases of JR32 and JR34, which go beyond the Planned text |
| | A long job that succeeds: push when the operation turns it on | JR33 |
| | A scheduled or destructive job that fails: push | JR34 |
| | A job that needs input: shown and pushed | JR35 |
| | Questions keep ADR 0018 | ADR 0018 stays; JR31 adds to it |
| | No waiting for input while holding a storage lock | JR31 |
| 14 Failure and upgrade | The previous release works with the new database format and socket messages | open. For today's job files JR4 leaves the record as it is; that 0.14.1 leaves the new file alone is not yet tested |
| | Update and rollback tested while a job of the old version runs | open |
| | Database failure (full, damaged, locked): normal changes refused | JR27, JR29 when the job status cannot be saved. A database failure that still lets the status be saved: open |
| | A named list of repair operations runs and logs to the journal | JR27, JR28 |
| | `hs-notify-failure@` does not need the daemon; the daemon is watched | open |
| | A request id; a double click or retry gets the same job | OP9, JR5 |
| | An interrupted job says how to inspect; a destructive step is never repeated by itself | OP12 |
| | Each operation has a time limit or a progress rule | OP3 |
| | A long quiet time alone never kills storage work | JR30 |

On acceptance, every part of **item 11** has a rule; for shell jobs the handover follows when their command moves (JR19). Every part of **item 12**
has a rule; for shell jobs "not guessed from the unit name" holds only once their command has moved (JR22). **Items 9, 10, 13 and 14 are not covered
as a whole:** their parts marked open stay Planned. For item 10, JR12 means that the core never changes a kind of item while an old command that
changes it does not use the same lock: the old commands of a kind change first, then the core change ships. That does not decide the other lock
files, the order and waiting of old commands, or the name of a holder that has no job.

## What changes in older records on acceptance

The text of these records is not edited. While this record is proposed, ADR 0004, 0018, 0034 and 0036 only say in their Status line that it is.

| Record | Change on acceptance |
|---|---|
| 0004 The job record | Decision 1: the record stays one JSON file with mode 0644; new job details are in a second file that only root can read (JR4). Decision 2: core jobs get another unit name (JR2, JR3); shell jobs keep the old one. The Consequences line "the record says cancelled before the unit is stopped" is reversed, for every job (JR21, JR23). |
| 0018 Interactive recipe runs | A run that got no answer shows as cancelled only after it has stopped (JR21). Added: a job does not wait for input while it holds a storage lock (JR31). Rules 7 and 10 stay. |
| 0034 The job system | Open point 1 is answered by JR32 to JR34 and JR36, except what open point 7 here names. Open point 2 is answered by JR28. Open point 7 is answered for the shared lock and the locks of items by JR6 to JR10 and JR12; other lock files stay open. Open point 4 stays open until the tests of JR16 have run. The Planned items: the table above. |
| 0036 Operations and system access | OP5 and open point 4 ("which lock files the core owns"): JR6 to JR10 and JR12. OP9 and OP12 say that the job record holds the stored plan and `after_interrupt`: on today's job files, new job details are in the file of JR4 and the record gets no key for them. |

## Consequences

- Easier: the runner can be built on today's files before #1340; a core change has one place for facts, locks, cancel and record; a full or damaged
  disk has a written behaviour instead of a job without a record.
- Harder: two kinds of job exist side by side, and job details are in a second file; a core job that can never stop cannot be stopped from the page;
  with JR27, a server whose job directory cannot be written refuses every normal change that is a job; the cancel pollers, the three stop paths and
  `recipe-orchestrate.sh` change with JR21 to JR23; `hs_job` stops being best effort, and every repair action, on each of its start paths, has to be
  told apart from a normal change.
- A core change for a kind of item waits for the work on every old command that changes that kind (JR12), ZFS pool commands included (JR9).
- With JR25, something hanging that today's wider check counts (a backup service, for example) blocks `hs reboot` and `hs shutdown`; the power button
  and `systemctl reboot` stay. `power.sh`, its help line in `registry.tsv`, `tests/power.sh` and the changelog change.
- Instance start and stop, the first change (JR37), waits for the tests and the lock in the old scripts, for every other old command that changes an
  instance (JR38) and for a release of the updated recipes (JR39).
- Follow-up: the pull requests of #1339; the test of JR4 before the new file is used and the tests of JR16 before the first password; hardware test
  steps in the tracker.

## Open points

Where a rule collides with the work, ADR 0035 allows no exception: the owner decides on the rule, the order or the scope.

1. **A holder without a job.** A shell change run in a terminal can hold the shared lock, and with JR12 a lock of an item, and has no job and no
   record, so JR6 "names the job in the way" has no job to name. JR13 speaks of the shared lock and the name of a job only; whether a note is written
   for a lock of an item that a shell command holds is not said either.
2. **Waiting and old commands.** How long a person's change waits for a held lock before it is refused is not decided (today 60 or 600 seconds,
   Context). Nor is it decided how an old command that is no job takes the locks of JR12: its order beside JR10, and whether it waits or refuses.
3. **The cache mover.** JR14 says "as today" and describes what sync and scrub do. The cache mover run by its timer ends quietly at once whenever
   the lock is held (Context). Whether it keeps that or follows the description is not answered.
4. **The other lock files** under `scripts/`: which of them the core takes over and their place in the order are not decided. An old command that
   changes a kind of item uses the item's lock (JR12); what becomes of another lock it holds today is open too. Whether any run holds two of them at
   once was not traced.
5. **Who sees the new job details.** Only root can read the file of JR4. Which of its content the job pages and `hs sys jobs record` show, and to
   which role, is not decided. In the jobs directory the file is in the host backup like the rest of `/var/lib/hs` (Context); no answer says whether
   it should be.
6. **When nothing can be written.** The unit of a core job reads what it was asked to do from the file of JR4. How a repair action that is a core job
   gets this when no file can be written (JR27, JR28) is not answered. Nor is it said how a refusal of JR24 learns the current step of a core job
   from units and locks (JR26) when the stored status is old or cannot be read.
7. **Presence and long jobs.** What "has a web page or terminal open" means (JR32) and how the core learns it is not decided and was not looked up.
   No rule says when a push is sent for a failed job that is long (JR33) and neither scheduled nor destructive.
8. **Changes that are not jobs.** Many shell changes run in the caller without `hs_job` (see the table in Context; also `token-change.sh`, ADR 0034).
   Whether JR27 refuses them, where there is no job status to save, is not answered.
9. **Changes to an instance that these rules may not reach.** JR39 waits for the release of the updated recipes; no answer says what holds on a server
   that still has an older recipe installed, or for a recipe that does not come from hobnix/recipes. Nothing is said about changes made outside
   Hobnix (the `incus` command, the Incus web page), which take no lock of Hobnix.
10. **Not checked:** how the pinned systemd handles `LoadCredential` (whether the unit keeps its copy after the original is removed, cleanup after a
   failed start; JR16 tests it first); how `v0.14.1` behaves beside the file of JR4 (read only; JR4 tests it first); whether a restore keeps that
   file's mode and owner; whether servers have swap; whether a transient unit survives `nixos-rebuild switch`; the cost of one unit per quick
   change; `jobs-answer.sh` and the web's job code; whether a ZFS pool change takes the bulk lock on a path not read here; the scripts that JR38
    names and the counts in JR39 (taken from the third comment, not checked for this record).
11. Not tested on hardware yet.

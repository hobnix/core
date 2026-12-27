# 0038: The job runner: the core starts its jobs, with locks, passwords, stop and failure rules

Status: Accepted (2026-11-29) by the owner, with the items marked **New (N1)** to **(N8)**. Amended (2026-11-29, #1339): the owner's decisions made after the record was merged are in "Amendment" below (JR26 to JR34, JR35 of 2026-11-30, JR36 to JR38 of 2026-12-01); the rules they widen or narrow say so.
Issue: hobnix/core#1339. Related: ADR 0004, 0005, 0018, 0033 (core and daemon), 0034 (job system), 0035 (no exceptions), 0036 (operations and system
access); hobnix/core#1340 (job records in the database).

Nothing here is built. Not tested on hardware yet.

How to read the Decision: every rule names its source. **A1 to A8** are the owner's answers of 2026-11-29
([first comment on #1339](https://github.com/hobnix/core/issues/1339#issuecomment-7248580103)). **B1 to B8** are the owner's answers of the same day
on the open points of the first draft ([second comment](https://github.com/hobnix/core/issues/1339#issuecomment-7249187537)). Rules marked **B8**
are details that the first draft proposed: the owner accepted them as written with the second comment (where such a line named another rule or
line, it gives the number that one has here). **C1 to C3** are the owner's answers on the first change
([third comment](https://github.com/hobnix/core/issues/1339#issuecomment-7253551286)). **D1 to D3** are the owner's answers on the instance lock
([fourth comment](https://github.com/hobnix/core/issues/1339#issuecomment-7253672414)). The questions behind the first answers came from a design
written by an agent from the code; nothing was built or run. Text marked **New (N1)** to **(N8)** is in none of these comments; the owner accepted it with the record. The list
"New since the owner's last decisions" gathers it.
The sources **E** to **I** came after the record was merged; they are listed in the Amendment.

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

- The writers set the directory to mode 0755, so every local account can list the names; a file's own mode decides who reads it.
- The places found that list the directory take only names that end in `.json`, each as a record. The code's other names there are `<id>.lock`,
  `<id>.*.stamp`, `<id>.*.tmp`, `<id>.code` and `.code.*`. No code was found that rewrites a file with another name.
- Retention (run when a record is made) removes with a record every file whose name begins with `<id>.`; no other cleanup that would remove
  such a file was found.
- The host backup takes all of `/var/lib/hs` apart from the disk mounts (`backup.sh`), so such a file is in it.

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
   The old record stays as it is. That old code (0.14.1) leaves this file alone is tested before the file is used.
   - **New (N4):** the new job details of a core job are the input, the plan, the targets, the request id and `after_interrupt`; the
     unit of JR3 reads the input from this file, and the record gets no new key.
   - **New (N5):** if the file lies in the jobs directory, its name, and that of a temporary file for it, does not end in `.json`, is none of the
     names the code makes there (Context), and begins with `<id>.`, so that retention removes it with its record.

   (Before first use, with the code of `v0.14.1` on a record that has such a file: listing the jobs does not show it as a job; every write of the
   record, a stop and reconcile leave its content, owner and mode unchanged; retention keeps it while the record stays and removes it with the
   record. Then tests: no account but root can read it, also while it is being written; it holds no password. For a place outside the jobs
   directory, the change also shows what removes the file when either version removes its record.)
5. **JR5. Request id** (B8). A repeated request id returns the same job (ADR 0036 OP9) for 24 hours, the web sends one id per click and the same id
   with another input is refused, so a double click or a retry within a day starts nothing twice. Where the id and the input it is compared with
   are stored: **New (N4)**, the file of JR4. (A test per case, with a fake clock.)

### Locks

6. **JR6. A shared lock and a lock per item** (A3). The shared storage lock stays for pools and disks, shared with the shell scripts, and there is
   one lock per item (for example one container). A refusal names the job in the way. (Tests: the lock of `bulklock.sh` and the core's exclude each
   other, both ways; two changes of one item exclude each other; the refusal text holds the name of the holding job. See open point 1 for a holder
   that has no job.)
7. **JR7. Lock files** (B8). The shared storage lock is `/run/hs-bulk.lock` and a lock per item is a file `/run/hs/lock/<kind>/<name>` made from the
   resource id (ADR 0036 OP5), so you can change two containers at the same time. (Test of the paths; two items of one kind do not block each
   other.)
   - **New (N1):** there is a lock over all instances, the file `/run/hs/lock/instance-all`. Whoever holds the lock of one instance also holds
     it shared. In these rules only unlock takes it exclusive, for its start of the instances, with the wait and the skip of JR25 (D2). The storage
     incident pause does not take it exclusive, because one held instance lock, such as that of an install that waits for hours, would then block
     the whole pause: it takes the locks of single instances one by one, each with the shared hold. In the order of JR10 `instance-all` comes after
     the shared storage lock and before the item locks. (Tests: while unlock holds it, no change of one instance starts, old commands included; while
     one instance is held, unlock starts no instance and the pause still pauses the others; two changes of two instances run at the same time.)
     *Changed by the owner 2026-11-29 (JR30): unlock is no longer the only one that takes `instance-all` exclusive. Update, rebuild and system
     rollback take it too. This replaces "only unlock takes it exclusive" above and in the table of new items (N1).*
     *Widened by the owner 2026-11-29 (JR33): applying a package bundle or a blueprint takes it too, a bundle for its whole run, a blueprint from
     its start through its Docker step only.*
8. **JR8. Pools and disks** (B8). A change of a pool or of a disk takes the shared lock and the pool's own file, a disk takes the file of its pool
   and has one of its own only when it is in no pool, so a change of one disk blocks every other change of its pool. (A test per case.)
9. **JR9. ZFS pools** (B8). The core takes the shared lock for ZFS pools too, which no ZFS pool change was found to do today, so while one pool or
   disk change of the core runs, you cannot start another one, also on another pool. (A test with two ZFS pools.) With JR12, the old commands that
   change a ZFS pool use the same locks before the core changes one.
10. **JR10. One order** (B8). A job takes the shared lock first and then the item locks sorted by their id, and when one is refused it gives back
    those it has, so you never see two jobs waiting for each other. **New (N2):** only a job whose targets need the shared storage lock takes
    it, so an instance start does not wait behind a sync or scrub. (Test of the order and of the release; a start of an instance runs while the
    shared lock is held.)
    - *Narrowed by the owner 2026-11-29 (JR31): an install's later take of a second instance does not follow the sorted order. It never waits:
      the header of `scripts/lib/ilock.sh` says that a process which already holds an instance lock never waits for another one ("late take"),
      so two holders cannot deadlock.*
11. **JR11. Kernel locks** (B8). The job process holds the locks as kernel file locks (`flock`), so after a crash you have no lock to remove by hand.
    (A test that kills the holder.)
    - **New (N3):** the job process takes the locks when it begins. Because the job id is given at once (OP9), a person's request is refused if
      a lock it needs is held at that moment, and a job that then loses the race for a lock ends refused, names the holder and has changed nothing.
      A scheduled job follows JR14. Which job state "refused" is stored as is not decided. (A test per case; one where the lock is taken between the
      request and the start of the job.)
      *Narrowed by the owner 2026-11-29 (JR31): an install that stops at its second instance has already changed things, unlike the job here
      that ends refused and has changed nothing.*
      *Narrowed by the owner 2026-11-29 (JR32): a test-lab run waits for the lock of each of its changes, so it is not refused when a lock is held
      as it starts, and it can fail after it has changed things.*
      *Narrowed by the owner 2026-12-01 (JR37): update all, started from the web or as a background job from a terminal, is not refused when
      one of its instances is held; that one fails and the others are updated.*
      *Narrowed by the owner 2026-12-01 (JR38): Pin MACs from the web with one instance busy is not refused as a whole; the others are
      pinned and the result is a failure.*
12. **JR12. No gap** (B6). A core change for one kind of item ships only after every old command that changes that kind uses the same lock. (The
    change that ships the first core change of a kind names every old command that changes the kind, and for each a test shows that it and the core
    exclude each other; review that none is missing.)
13. **JR13. Who holds the shared lock** (B8). Whoever holds the shared lock, the shell functions included, writes the name of its job into a note
    beside the lock, which is how a refusal can tell you which shell job is in the way. (Test: a shell job holds the lock and the core's refusal
    names it.)
14. **JR14. A lock that is held** (B7). A scheduled job that cannot get a lock behaves as today: it skips quietly during a pool change; if something
    else holds the lock for 30 minutes, it fails and notifies.
    - **New (N6):** "as today" means that each command keeps its own behaviour; the sentence above describes sync and scrub, and the cache
      mover run by its timer keeps ending quietly at once whenever the lock is held (Context).
    - **New (N8):** a person's change is refused at once (for the waits of JR25 see N7). The source is item 8 of the Locks list in the first
      draft of this record. The second half of that item, about timer jobs, was replaced by B7; whether the owner's "accepted as written" (B8) covers
      this first half is not clear, so merging confirms it.

    *Narrowed by the owner 2026-11-29 (JR32): a change of a test-lab VM waits up to 30 minutes for its lock and then fails, also in a run that a
    person started and in the background job that the nightly timer starts. This replaces "a person's change is refused at once" (N8) for these
    changes.*

    *Made precise by the owner 2026-12-01 (JR38): the nightly MAC run has one limit of 30 minutes for the whole run, not one for each
    busy instance.*

    (A test per case and per scheduled command.)
15. **JR15. No queue** (B8). There is no general queue, so you start a refused change again yourself. (Review.)

### Passwords

16. **JR16. Handover** (A4, B8). A password reaches a job by a private handover by systemd. A root-only file in memory is removed right after the job
    starts, also when the start fails. After a reboot the job asks for the password again. How the handover behaves is tested before code uses it.
    Unencrypted swap can still bring memory to disk.
    - The handover is systemd's `LoadCredential=`, not `SetCredential=` (which puts the value into the unit's properties and the start call), and you
      notice no difference.
    - The password is never written to a log either (arguments, environment and records are covered by ADR 0036 SA6 and ADR 0004 rule 7), so you
      never find it in the journal or in a job's saved output.
    - This applies to core jobs, and a shell job keeps its file under `/run/hs` until its command moves, so for those the file stays until the job
      reads it, and until the next reboot when the job dies before that.

    (Tests as root or in the VM before the first use; then: the file is gone after a good and after a failed start; the fake systemd is asked for
    `LoadCredential=`; a search of the output and the journal of a test job finds no password; the tests of the shell commands stay.)
17. **JR17. A lost password** (B8). A job whose password was lost in a reboot ends as `interrupted` and nothing starts it again by itself, so you
    start it again and type the password then. (A reconcile test.)

### Stop

18. **JR18. Stop** (A5, B3, B8). Every job, old ones included, shows as cancelled only after it has really stopped.
    - **Core jobs:** a job that can stop only at a safe point waits for it, a job that can never stop is refused with the reason, and there is no
      force stop.
    - **Old shell jobs until they move:** a risky one can still be stopped halfway, but the web page and both terminal commands all ask for the typed
      word `stop`. A shell job has no declared stop class and keeps today's stop until its command moves, the typed word `stop` for the units on the
      list in `jobs-change.sh` included. `hs job stop` and `sys jobs stop` apply the same checks and write the same record as the stop from the web,
      so there you can now be refused or asked for the word.
    - **A cancel is a request:** it is stored as a request while the record keeps its state, and the scripts that poll `hs_job_cancelled` read the
      request, so after you press stop the job shows as running, with the request, until it has ended.
    - **New (N4):** the request is stored in today's `cancel` key of today's record, for shell and core jobs, with its shape unchanged
      (`requested_by`, `at`, `safe`); it does not go into the file of JR4. Today the key is written only together with the state `cancelled`, and
      `hs_job_cancelled` reads the state, not the key (`job-record.py`), so it has to read the key instead. `v0.14.1` knows the key and keeps it when
      it rewrites a record; its `finish` on a record that is still running ends it as `ok` or `failed` and leaves the key. The web's job page shows
      "Cancel requested" whenever the key is there (`JobRecords.svelte`). Read, not tried.

    (A test with a fake cancel per class, ADR 0036 OP11; for shell jobs, the same tests for all three paths, where a listed unit is not stopped
    without the word; a test per path that writes `cancelled`, where the record does not say it while the unit is active; a test per polling
    script.)

### Update, rebuild, rollback, reboot, shutdown

19. **JR19. What running jobs block** (A6, B2, B4, B8).
    - `hs update`, `hs rebuild` and `hs system rollback` refuse while a job that is unsafe to stop is running, and name it. "Unsafe to stop" means a
      core job in a step that must not be cut off (declared `at-safe-point` or `never`), and a shell job whose unit is on the risky list in
      `jobs-change.sh`, so an update is refused during a pool change, sync or scrub and not during a shell job outside that list.
    - `hs reboot` and `hs shutdown` refuse too and keep today's wider check (any `hs-job-*` unit, the bulk lock and the listed services), so they are
      refused in more cases than an update. So you cannot use Hobnix to switch off or roll back past an unsafe job.
    - `hs reboot --force` and `hs shutdown --force` are removed. In an emergency the power button or `systemctl reboot` still works, because Hobnix
      does not block them, and reboots from outside Hobnix are not blocked.
    - These refusals look at running units and held locks and not only at job records, so they also work when the job status cannot be saved (open
      point 5 for the step of a core job).

    - *Widened by the owner 2026-11-29 (JR26): update, rebuild and system rollback also refuse while any instance is being changed, also when no
      unsafe job is running. The rest of this rule stays.*

    (A test per command with an unsafe job running; for reboot and shutdown also one per part of the wider check; both refuse `--force` and no
    refusal text offers it; one with no readable record.)

### The job status cannot be saved

20. **JR20. The job status cannot be saved** (A7, B5, B8). Normal changes are then refused, for shell jobs too. Repair actions still run and write to
    the system log. The refusal applies when a job starts, and a running job is not stopped because a later write of its status fails, so such a job
    finishes while the job list can show old information. The repair actions are:
    - unlock (`hs unlock`);
    - disk recovery (`hs disk <member> recover` and `recover-finish`), the actions of `hs storage incident`, and the `hs apps` clean-up after a
      failed install;
    - update (`hs update`, `hs system update`) and rebuild (`hs rebuild`, `hs system rebuild`);
    - system rollback (`hs system rollback` only, not the rollback of a share, an instance or a package);
    - freeing system space (`hs system gc`, because `hs cleanup` only reports, so `hs share cleanup` is refused like any normal change);
    - reconcile (`hs jobs reconcile` and the service at boot), so after a reboot it still tries to mark interrupted jobs and tells the system log
      what it could not write;
    - `hs reboot` and `hs shutdown`, still blocked by unsafe jobs (JR19), so you can restart a server whose disk is full.

    (With a job directory that cannot be written: a normal change of the core and one of a shell job start nothing; each repair action, on each way it
    starts, runs and its log line is there. A later write that fails stops no job.)

### Time limits and questions

21. **JR21. Quiet storage work** (B8). Each operation keeps to its declared time limit or quiet time (ADR 0036 OP3), but a long quiet time alone
    never kills storage work, so a slow disk job is not stopped because it says nothing for a while. (A test with a fake clock.)
22. **JR22. No waiting with a storage lock** (B8). A job does not wait for your answer while it holds a storage lock and asks as much as it can in
    the plan, so you answer most questions before the start and a waiting job does not block other disk work. (A test that a question while a
    storage lock is held is an error; review of the plans.)

### Notifications

23. **JR23. Pushes** (A8, B8). For core jobs:
    - An operation counts as quick unless it declares a push on success (ADR 0036 OP3), so a quick job that ends well sends you no push and a long
      one does when its operation asks for it.
    - A push for a failed quick job is sent only when the person who started it has no web page or terminal open when it ends (open point 6).
    - A scheduled or destructive job that fails always sends a push, also when it is quick and you have the page open, which goes before the line
      above.
    - A job that needs your input is shown on the page and pushed, so you learn that it waits.

    *Made precise by the owner 2026-12-10 (open point 6, #1339 step 11c): "has a web page open" means a web session of that person seen in
    the last 60 seconds in `sessions.json`; a terminal does not count. A failed long job always pushes. The unit keeps `OnFailure=` so a
    killed job still pushes; `hs-notify-failure@` runs `scripts/job-failure-push.sh`, which stays quiet only for a quick, not destructive
    job that a person started (record `source` web or cli) and pushes in every other case, also when a file cannot be read. The two facts
    "long" and "destructive" are keys of the details file (JR4), missing in an earlier file and then false.*

    A shell job keeps today's pushes until its command moves, so a failed shell job still sends a push while you watch it. (A test per case, with and
    without an open page or terminal; the pushes of `hs_job` are unchanged.)

### The first real change: instance start and stop

24. **JR24. Instance start and stop first** (C1, C2, C3, with B6).
    - The first real change for the Rust job runner is instance start and stop. Tests of today's behaviour and a per-instance lock in the old scripts
      come before the Rust part.
    - The lock of an instance covers every change to it, not only the run state: settings, devices and shared folders, snapshots, create, delete,
      restore, pause, start and stop. The Rust change ships only after every old command that changes an instance takes this lock.
      *Narrowed and made precise by the owner 2026-11-29 (JR27): "every change" means a change from outside; a command run inside needs no lock,
      with one exception; a change of the instance's own disk volume counts, `incus file` does not. How the old commands are checked: JR28, JR29.*
    - Recipes (hobnix/recipes) change instances only through helpers the core provides, and a check in the recipes repository refuses direct
      commands. The Rust change takes over only after the updated recipes are released.

    **The list of old commands is not complete.** The third comment names, as found so far: `manage-ct.sh`, `recipes/_lib.sh`, `create-share.sh`,
    `share-delete.sh`, `storage-incident.sh` (pause and resume), `mac.sh`, `manage-shares.sh` and `share-cache.sh`. The lock spec has to establish
    the whole list.
    `health-check.sh`, which the fourth comment names, belongs with them: it runs the pause of `storage-incident.sh` for the automatic
    freeze. Today it
    skips that pause once the paused list is not empty, so the retry of JR25 needs a change in it.
    The third comment also counts, in a local copy of hobnix/recipes that may be behind, 24 direct `incus` changes in the `run.sh` of 9 recipes,
    6 of them run-state changes in 5 recipes.

    (The tests of today's behaviour pass on the old scripts, and the lock is in them, before the Rust change is merged. For each command of the list
    a test shows that it and the core exclude each other; review that none is missing. The check in hobnix/recipes, which by ADR 0035 has no allow
    list, has a test that it refuses a direct command; review that the release is out before the Rust change takes over.)

25. **JR25. The instance lock in three cases** (D1, D2, D3).
    - **Storage incident pause:** the pause waits 10 seconds for a held instance lock, pauses every instance it can, and names the others with the
      job that holds them. It never goes past a lock. The automatic freeze (`autoMitigateFreeze`) tries the skipped instances again at its next
      run. Today `health-check.sh` runs `storage-incident.sh pause --yes` for it only while the paused list is empty, so it does not try
      again once anything is in the list.
    - **Unlock and start-up:** unlock waits up to 60 seconds before it starts the instances. If a job still holds one, unlock finishes the disks,
      skips the automatic instance start and names the job; you start the instances afterwards.
      *Made precise by the owner 2026-11-30 (JR35): unlock then starts nothing of Incus, and no winbind on a server joined to a domain; you run
      `hs unlock` again.*
    - **App installs:** an install holds its instance's lock for the whole install, from its first change to the end, also while a terminal install
      waits for an answer. Other changes of that instance are refused and name the install job.
      *Added by the owner 2026-11-29 (JR26): while an install holds the lock, also while it waits for an answer, update, rebuild and system
      rollback are refused too.*
      *Narrowed by the owner 2026-11-29 (JR34, not built yet): an install that ends with a rebuild frees its instance after its last change,
      before the rebuild.*
      *Added by the owner 2026-11-29 (JR31): for a second instance of an install, the lock is taken when the install first changes that instance
      and held to the end; when another job holds it then, the install stops there.*

    **New (N7):** these waits and this holding go before JR14, JR22 and N3 where those say otherwise.

    (With a held lock and a fake clock: the pause ends after the wait, pauses the free instances, names the others and their job, and the
    next run of the automatic freeze tries them again; unlock opens the
    disks, starts no instance and names the job. During an install, also one that waits for an answer, another change of the instance is refused
    and names the install.)

### New since the owner's last decisions

None is in a comment of the owner. The owner accepted them with the record (2026-11-29).

| | What is new | Rule |
|---|---|---|
| N1 | A lock over all instances (`/run/hs/lock/instance-all`): shared for each holder of one instance's lock, exclusive only for unlock's start of the instances, never for the storage pause; its place in the lock order. *Changed by the owner 2026-11-29: also exclusive for update, rebuild and system rollback (JR30). Widened the same day: also for applying a package bundle, and for a blueprint through its Docker step (JR33)* | JR7 |
| N2 | Only a job whose targets need the shared storage lock takes it | JR10 |
| N3 | The job process takes the locks; a request is refused if a lock is held then; a job that loses the race ends refused, with nothing changed. *Narrowed by the owner 2026-12-01: not update all from the web or as a background job from a terminal (JR37), and not Pin MACs from the web as a whole (JR38)* | JR11 |
| N4 | Which details of a core job go into the root-only file (input, plan, targets, request id, `after_interrupt`), the unit reads the input there, the record gets no new key; a cancel request, of shell and core jobs, uses today's `cancel` key | JR4, JR5, JR18 |
| N5 | The names that file may have in the jobs directory | JR4 |
| N6 | "As today" means each command keeps its own behaviour, the cache mover included | JR14 |
| N7 | The waits of the pause and of unlock, and the lock held through an install, go before JR14, JR22 and N3. *Narrowed by the owner 2026-11-29: not through the rebuild at the end of an install (JR34)* | JR14, JR25 |
| N8 | A person's change is refused at once (item 8 of the Locks list in the first draft). *Narrowed by the owner 2026-11-29: not the changes of the test lab (JR32)* | JR14 |

Also written for this record and not asked one by one: the checks in parentheses, the table below and "What changes in older records".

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
| | Refresh signals after success, failure and cancel; reconcile after a crash or reboot | OP5, OP12; reconcile when the status cannot be saved: JR20 |
| | Scheduled work that changes something is a job; routine health reads are not | open (OP6 knows a system requester; the rule is not stated) |
| 10 Locks | Each operation declares what it reads and needs to itself | OP5 |
| | A lock on a pool covers its disks | JR8; a pool change beside a change of an instance on that pool: open (open point 9) |
| | The job process holds `flock`s, so a crash frees them | JR11 |
| | Rust and bash use the same lock files while both exist | the shared storage lock: JR6, JR7; the locks of items: JR12, as a condition for shipping a core change of that kind; for instances JR24 (open point 8) and N1. Other lock files: open (open point 3) |
| | All at once or one fixed order | OP5 (targets sorted); JR10. For old commands that are no job: open (open point 2) |
| | A conflict is refused and names the job in the way | JR6, JR13, JR25, N3, N8. A holder without a job: open (open point 1) |
| | A scheduled job may wait or end `skipped` | JR14, N6; the automatic freeze: JR25 |
| | No general queue yet | JR15 |
| | No update or reboot beside a job that cannot safely be interrupted | JR19, for what is started through Hobnix; reboots from outside are not blocked |
| 11 Passwords | A root-only file in memory, handed over by systemd, the original removed | JR16; shell jobs once their command has moved |
| | Never in argv or the environment; never in a record | SA6; ADR 0004 rule 7; not in the file of JR4 either |
| | Never in a log | JR16 |
| | Answers to questions take the same care (ADR 0018 rules 7 and 10) | ADR 0018 rules 7 and 10, accepted and unchanged |
| | Lost in a reboot: the job is interrupted and it is asked again | JR16, JR17 |
| 12 Cancel | Each operation or phase declares now, at a safe point or never | OP3, OP11; JR18; shell jobs have no declaration until they move |
| | Not guessed from the unit name | core jobs: OP3. Shell jobs keep the list of unit names until their command moves (JR18, JR19) |
| | A cancel is a request; `cancelled` only after the job stopped | JR18, OP11; where the request is stored: N4 |
| | No promise of automatic rollback | OP11 |
| 13 Notifications | A quick job a person started: result in the page or CLI | open |
| | A quick job a person started: no push | success: JR23. A failure is pushed in cases JR23 names, which go beyond the Planned text |
| | A long job that succeeds: push when the operation turns it on | JR23 |
| | A scheduled or destructive job that fails: push | JR23 |
| | A job that needs input: shown and pushed | JR23 |
| | Questions keep ADR 0018 | ADR 0018 stays; JR22 adds to it |
| | No waiting for input while holding a storage lock | JR22 |
| 14 Failure and upgrade | The previous release works with the new database format and socket messages | open. For today's job files JR4 leaves the record as it is; that 0.14.1 leaves the new file alone is not yet tested |
| | Update and rollback tested while a job of the old version runs | open |
| | Database failure (full, damaged, locked): normal changes refused | JR20 when the job status cannot be saved. A database failure that still lets the status be saved: open |
| | A named list of repair operations runs and logs to the journal | JR20 |
| | `hs-notify-failure@` does not need the daemon; the daemon is watched | open |
| | A request id; a double click or retry gets the same job | OP9, JR5 |
| | An interrupted job says how to inspect; a destructive step is never repeated by itself | OP12 |
| | Each operation has a time limit or a progress rule | OP3 |
| | A long quiet time alone never kills storage work | JR21 |

On acceptance, every part of **item 11** has a rule; for shell jobs the handover follows when their command moves (JR16). Every part of **item 12**
has a rule; for shell jobs "not guessed from the unit name" holds only once their command has moved (JR18). **Items 9, 10, 13 and 14 are not covered
as a whole:** their parts marked open stay Planned. For item 10, JR12 means that the core never changes a kind of item while an old command that
changes it does not use the same lock: the old commands of a kind change first, then the core change ships. That does not decide the other lock
files, the order and waiting of old commands, the name of a holder that has no job, or a pool change beside an instance change (open point 9).

## Amendment (#1339, owner decisions of 2026-11-29, after acceptance): the instance lock

The owner made these decisions after this record was merged. The rules above keep their text; where a rule below widens or narrows one of them, a
note in italics at that rule says so. The sources, comments of 2026-11-29 on #1339:

- **E1, E2:** the two answers on two lock rules ([fifth comment](https://github.com/hobnix/core/issues/1339#issuecomment-7254338912)).
- **F:** the decision on the lock test ([sixth comment](https://github.com/hobnix/core/issues/1339#issuecomment-7257027936)).
- **G:** the decision on the lock helper ([seventh comment](https://github.com/hobnix/core/issues/1339#issuecomment-7257659035)).
- **H:** the decision on two more kinds of change ([eighth comment](https://github.com/hobnix/core/issues/1339#issuecomment-7258903488)).
- **I1, I2:** the two decisions on updates and on Pelican ([ninth comment](https://github.com/hobnix/core/issues/1339#issuecomment-7259847291)).
- **J:** the decision on how the test lab locks its VMs ([tenth comment](https://github.com/hobnix/core/issues/1339#issuecomment-7260369312)).
- **K1, K2:** the two decisions from the review of the update, rebuild and rollback step
  ([comment](https://github.com/hobnix/core/issues/1339#issuecomment-7262086351)). K1 is on an app install that ends with a rebuild, K2 on
  blueprints and package bundles.
- **K3:** the decision on how a blueprint locks, which corrects K2 for blueprints
  ([comment](https://github.com/hobnix/core/issues/1339#issuecomment-7263283427)).
- **L:** the decisions of 2026-11-30 on `hs unlock`, given while that step was built; no comment on #1339 is linked here.
- **M:** the three decisions of 2026-12-01 on recipes, made before that step was built
  ([comment](https://github.com/hobnix/core/issues/1339#issuecomment-7306767819)), and the correction that the apps live in
  hobnix/official ([comment](https://github.com/hobnix/core/issues/1339#issuecomment-7306893952)).
- **O:** the three decisions of 2026-12-01 on `hs ct`, made before that step was built
  ([comment](https://github.com/hobnix/core/issues/1339#issuecomment-7314797792)). There is no source N: N1 to N8 name other things here.
- **P:** the decision of 2026-12-01 that extends the second one of O to update all as a background job from a terminal
  ([comment](https://github.com/hobnix/core/issues/1339#issuecomment-7316599163)).
- **Q:** the three decisions of 2026-12-01 on `hs mac` and `hs share add`, made before that step was built
  ([comment](https://github.com/hobnix/core/issues/1339#issuecomment-7317612274)).

The checks in parentheses were written for this amendment and not asked one by one, like those of the rules above. When the comments of G and H
were written, the scanner (#1475) and the lock library (#1480) were merged. This amendment did not check what they do.

26. **JR26. Update, rebuild, rollback and a changing instance** (E1). Rebuild, update and system rollback refuse, without waiting and naming the
    job, while any instance is being changed, including an app install that waits for an answer. This is wider than JR19 as it rests on B4 (unsafe
    jobs only), which otherwise stays. The reason: NixOS restarts the Incus service during the switch when the service changed, which cannot be
    told beforehand. This was read from the pinned nixpkgs module (a soft restart, running instances keep running). That Incus then starts
    stopped instances which are set to start at boot is expected, not tested. A holder that has no job: open point 1.
    (Per command: with one instance held, also by an install that waits for an answer, it is refused at once, names the job and has switched
    nothing.)
    - How these commands hold the lock: JR30.
    - *Made precise by the owner 2026-11-29 (JR32): a test-lab VM is being changed only while a change of it runs, so a test-lab run that is
      between two changes does not make these commands refuse.*
27. **JR27. What the instance lock covers** (E2, H). The lock covers what Hobnix changes about an instance from outside.
    - A command run inside an instance needs no lock, except a reboot or shutdown written out in Hobnix's own code (E2).
    - A command a person types that shuts the instance down is not blocked, as today (E2).
    - A change to the instance's own disk volume from outside (`incus storage volume` set, delete, rename, snapshot and the like on that volume)
      needs the instance lock (H). When H was written, the merged lock library (#1480) did not count it as a change; the pull requests that make
      commands take the lock add it.
    - Copying or deleting files in an instance from outside (`incus file`) needs no lock, like commands run inside (H). The merged library did
      not count it as a change either.

    (A test per case: with no lock held, a plain command run inside and an `incus file` copy or delete run; a reboot or shutdown written out in
    Hobnix's code and a change of the instance's own disk volume are refused.)
28. **JR28. One helper that checks when it runs** (F, G). Every change to an instance goes through one helper that checks the lock when it runs
    (F). The helper reads each command it is given, works out which instances the command changes and refuses when they are not locked (G). The
    library is split into one file for the locking and one for reading commands (G). Considered and not chosen (G): scripts that name the
    instances themselves, and only requiring that some instance lock is held.
    - **Limit** (G): the check at run time covers only commands that go through the helper.

    (Tests of the helper: a change of an instance that is not locked is refused and not run.)
29. **JR29. The test for changes that skip the helper** (F, G). A test finds changes which skip the helper. It refuses unusual script forms
    instead of following them (F). Considered and not chosen (F): merging the test as it was in #1475, and sending reads through the helper too.
    A study estimated that the second would shorten the test by less than half and could mean editing about five times as many places
    (estimates, nothing built).
    - **Limit** (G): the scanner cannot prove that no change is missing. Code built as text at run time that does not name the program is
      invisible to any scan of the text. So a pass of this test, with the check of JR28, does not show that every change takes the lock; where
      JR12 and JR24 ask for review that no old command is missing, that review stays.

    (A test of the test: an unusual script form is refused.)

30. **JR30. Update, rebuild and rollback hold `instance-all`** (I1). Update, rebuild and system rollback take the lock over all instances
    (`instance-all`) exclusive, without waiting, and hold it for the whole run. While one runs, instances cannot be started, stopped or changed
    through Hobnix. This changes JR7 and N1, by which only unlock took that lock exclusive. Before it is built, it is checked that nothing the
    update itself starts needs an instance lock. Considered and not chosen: holding it only while the new system is applied, and only checking at
    the start.
    - What others do meanwhile follows the rules above, and this decision adds none: whoever holds one instance holds `instance-all` shared (JR7),
      so no such hold is possible during the run; a scheduled job that cannot get a lock follows JR14 with N6; a person's change follows N8 and
      N3; the storage incident pause, which takes single instances each with the shared hold (JR7), and unlock's start of the instances have JR25.
      A holder that has no job: open point 1.
      *Narrowed by the owner 2026-11-29 (JR32): a change of a test-lab VM by the test lab, also by a person's run, waits for the update instead of
      being refused.*
    - *Widened by the owner 2026-11-29 (JR33): applying a package bundle or a blueprint takes `instance-all` too. A bundle holds it for its whole
      run. A blueprint holds it from its start through its Docker step and frees it before it installs its apps.*
    (Per command: from its start to its end no change of an instance starts through Hobnix; the check of what the update starts is done before
    the lock is built in.)
31. **JR31. A second instance of an app install** (I2). The lock work does not wait for an updated recipe. When an app install has a second
    instance (Pelican), the core takes that instance's lock when the install first changes it and holds it to the end. When another job holds it
    at that moment, the install stops there. An updated recipe that declares both instances at the start comes later. Considered and not chosen:
    waiting for a core release and then the updated recipe.
    - Such a stop can come after the install has changed things. That this differs from N3, by which a job that loses the race ends refused and
      has changed nothing, is part of the decision: the owner was asked with the words "If another job is using it then, the install stops
      partway". The later take also does not follow the sorted order of JR10; the notes at JR10 and N3 say so.
    - The third point of JR24 is not changed by this: the Rust change takes over only after the updated recipes are released.
    - *Narrowed by the owner 2026-11-29 (JR34, not built yet): when the install ends with a rebuild, it frees its instance after its last change,
      before the rebuild, and not at the end.*
    (A free second instance is taken at its first change and stays held to the end; one that another job holds stops the install before that
    instance is changed, and the refusal names the job.)
32. **JR32. The test lab locks per change, then waits** (J). Each change to a test VM locks it only while that change runs. When the lock is
    busy, for example during an update, the step waits up to 30 minutes and then fails. This also applies to runs that a person starts, because
    refusing halfway could leave test VMs behind, and to the background job that the nightly timer starts. No lock is held over a whole run. Part
    of the decision: a person can still change a test VM between two steps, as today. Considered and not chosen: holding the lock for the whole
    run, which would have refused updates, rebuilds and rollbacks until the run ends (JR30).
    - Written for this amendment and not asked: a change of two VMs takes both locks in one call, and nothing waits while it holds a lock. The
      deletion of an old golden copy does not wait: a busy one is kept and a later run deletes it. A cleanup that cannot get a lock names the VM
      that is left and the command that removes it; before it waits it says both, so they are in the log also when the wait is cut off. The power
      off that the harness types into the console after the install is a written-out stop (JR27): the VM is locked from before it is typed until
      the VM has stopped. The test lab's virtual disks are custom volumes, no instances, and need no lock (JR27).
    - **Not waited for:** during a pool change a caller marked as a timer (`HS_CALLER=timer`) keeps the quiet skip of JR14 and does not wait, so
      the step fails at once (the background job that the nightly timer starts is marked as a job).
    - **Limits:** the harness (`scripts/dev/nested.sh`) is that of the fetched ref and takes its locks with the library of its own checkout, so
      the harness of a ref from before this rule takes none. The test lab also limits the time of one harness run (45 minutes by default), and a
      wait of a step inside the harness counts within that limit. The `timeout` around a harness run does not cut the wait of a cleanup short, so
      a run can overrun by up to 30 minutes for each VM its cleanup waits for. A job that systemd stops does not get 30 minutes for its cleanup:
      the unit's stop time limit ends it.
    (Per change: it runs under the locks of exactly the VMs it changes; no lock is held while the harness runs; with a held lock it waits, then
    fails and changes nothing; with a lock that is freed in time it goes on.)
33. **JR33. Package bundles and blueprints lock all instances** (K2, K3). Applying a package bundle or a blueprint locks all instances from its
    start, so nothing is left half done. While the lock is held, no instance can be started, stopped or changed through Hobnix, as during an
    update. This widens the rule on who may lock all instances (JR7, N1, JR30). The reason, as the owner was asked: both change settings and then
    rebuild; with a check at the start only, an instance that gets busy later makes the rebuild fail, which leaves a blueprint half applied without
    its Docker step and a bundle's parts switched on until a rebuild.
    - **A package bundle** keeps the lock from its start to its end (K2, K3).
    - **A blueprint** keeps it through settings, parts, the rebuild and the Docker step, then frees it before it installs the apps (K3). This
      narrows "to the end" for blueprints only. The reason: a blueprint installs each of its apps as a separate job, so a lock held to the end
      would refuse an app that needs a rebuild. A blueprint is still never left half applied without its Docker step. A failed app does not stop
      the others, and applying again retries it.
    - Considered and not chosen: only checking at the start (K2, K3), and installing the apps inside the blueprint job, which changes how app
      installs work (K3).
    - Written for this amendment and not asked: a blueprint takes the lock also when it has nothing to rebuild, and the request to apply one is
      refused to the person while an instance is held (N3).
    (Written for this amendment and not asked: with one instance held, applying either is refused, names the holder and has changed nothing; every
    step of a blueprint through Docker, and every step of a bundle, runs under the lock; the lock is free when a blueprint starts its first app
    install, after success and after a failure.)
34. **JR34. An app install that ends with a rebuild unlocks before it** (K1). Such an install frees its instance after its last change, then
    rebuilds. Others are blocked only during the rebuild. If another job takes an instance just before it, the rebuild step fails and that step
    can be retried. This narrows the rule that an install holds its lock for the whole install (JR25, N7) and holds the lock of a second instance
    to the end (JR31). The reason, as the owner was asked: the two clash, because a rebuild needs the lock over all instances (JR30), so the
    install's own lock would block its rebuild step. Considered and not chosen: an install that will rebuild locks all instances from its start,
    also while it waits for an answer.
    - Not built now: it belongs to the later step that gives app installs their lock.
      *Built for recipes 2026-12-01: how, in JR36.*
    (Written for this amendment and not asked: the install holds no instance lock when its rebuild starts; with an instance that another job
    holds then, the rebuild step fails, and a retry of that step runs it.)
35. **JR35. What unlock leaves off when an instance stays busy** (L). Starting the Incus daemon also starts the instances, so the skip of JR25
    ("skips the automatic instance start") means that unlock starts nothing of Incus: not the daemon, not its socket and not the startup unit.
    It opens the disks, starts the other waiting services, names the job in the terminal and in the answer to the web, and ends as a successful
    unlock (exit 0). To start Incus and the instances, a person runs `hs unlock` again. This says what "you start the instances afterwards" in
    JR25 means.
    - **Samba on a server that is joined to a domain** (`adDomain` is set, so winbind is in the list of units that wait for the unlock): unlock
      then starts no `samba-winbindd`, also when the domain controller runs somewhere else, and says so. The next `hs unlock` starts it after
      Incus and after its wait for the controller. The reason: winbind without a controller that answers makes every user lookup wait, and with
      Incus off unlock cannot ask whether the controller is one of its instances. The other Samba service starts as before. Until then, logins
      that need the domain do not work, also with a controller elsewhere.
    - Considered and not chosen for the skip: starting Incus after the wait (it would pass the lock) and waiting until the job ends.
    - **While Incus is starting, Ctrl-C and a dropped SSH connection do not stop unlock.** From the moment it holds the lock until the start has
      ended (done, failed or timed out), unlock ignores INT and HUP, and a line it cannot write to a terminal that is gone does not end it. It
      says so before the start. So it keeps the lock as long as it waits for that start. Before and after, signals act as before. The reason:
      systemd goes on with a start it was asked for, so the instances would start without the lock if unlock ended. This covers INT, HUP and
      such writes only: a killed process (`kill`) frees the lock while systemd goes on.
    - **A start of Incus that fails** (after the review of this step): still holding the lock, unlock switches Incus off. First it blocks
      every start: it creates `/run/hs/incus-off`, and `incus.service`, `incus.socket` and `incus-startup.service` start only without that
      file (a second condition beside the one on the locked storage). The reason: the first stop can take 30 s while the socket takes
      requests, also ones the web interface makes by itself; systemd would wake the daemon after that stop, it would start the instances
      without the lock, and the socket's stop would then stop every one of them. With the block that start is skipped, because systemd
      checks the conditions when a start runs. The next unlock removes the file under the lock, before it clears the failed states and
      starts; a reboot clears it. Update, rebuild (also with `--verbose`) and system rollback remove it too (owner decision), when they
      hold the lock over all instances and right before they switch, so the switch starts Incus under their lock; what rebuilds through
      rebuild.sh does the same. A refused run, a dry run and an update with nothing to rebuild keep it. A run that fails puts nothing
      back; the usual check and rollback of an update apply. After a failed build the units stay stopped. After a switch in which Incus
      did not start properly, its socket or its own restart can start it once the lock is free, as after any switch. When the file cannot be written, or the loaded units do not have the condition
      (a build from before it), unlock stops nothing and says that Incus may still start, with the reason. Then it stops
      `incus.service` alone, then `incus.socket`, then clears the failed states, never with one call for both stops, and does not make the
      second stop when the first failed. The signals stay ignored during this. The reason: after the failed start the socket can be listening,
      and any later request, also one the web interface makes by itself, would start the daemon, and with it the instances, without the lock.
      The reason for the order: systemd stops `incus-startup.service` together with the socket, and that unit's stop stops every instance
      while the service is active. Unlock then asks Incus nothing, does not wait for the domain controller, starts no winbind on a server
      joined to a domain, and ends with 0. What it says: the start failed and Incus is off until `hs unlock` runs again (terminal, answer to
      the web, push message); instances that had already started keep running; while Incus is off, shutting the server down does not stop them
      cleanly, so run `hs unlock` again before a shutdown. The terminal also says that until then systemd skips every start of Incus. When a
      stop fails, all three places say that Incus may still start.
    - **A second `hs unlock` with nothing left to unlock.** With encrypted ZFS pools only, nothing shows as left to unlock once they are
      open. When there is no LUKS device, there are encrypted ZFS roots and all of them are open, Incus is one of the units that wait for the
      unlock and it does not run, unlock goes on to start the waiting units and asks no passphrase. With Incus running it ends as before, and
      with a LUKS device it asks for the passphrase as before. With a configured vault that is not open (its device is missing) this second
      run is refused and starts nothing. This run also needs that the storage is not marked as locked: while it is (a boot with a recorded
      LUKS disk that is not plugged in), not everything is open, so unlock behaves as before and the marker stays. A server without any
      encryption behaves as before: unlock says that it found no encrypted disk or
      pool and starts nothing. The web interface still unlocks only a locked server.
    (Written for this amendment and not asked: with both the daemon and the startup unit running already, unlock takes no lock, does not wait and
    says that Incus is running. With a held instance, unlock starts nothing of Incus and no winbind, ends with 0 and names the job; with the job
    done, the next unlock starts Incus under the lock, then winbind after the controller. With Ctrl-C and a hangup sent to the process group
    during the start or the switch-off, and its output closed, the lock stays held until that ends, and unlock finishes. With a start that
    fails, unlock stops the service, then the socket, under the lock, and calls no Incus client; with a first stop that fails it makes no
    second one. With encrypted ZFS only, a second unlock with the pools open starts Incus without a passphrase; with ZFS without encryption
    or with no pool, and Incus down, it starts nothing; with a vault that is not open it is refused. The block is there at both stops and
    gone at the next clearing and start, and stays while an instance is held; when it cannot be written, or one of the three units lacks the
    condition, nothing is stopped. An evaluation of the configuration shows both conditions in all three unit files, and each unit wanted by
    a target. With stand-ins for the switch, update, rebuild and rollback find no block at it, and a refused or dry run keeps it. With
    the marker of the locked storage, a second unlock starts nothing and keeps the marker.)
36. **JR36. How a recipe takes its instance locks.** The helpers of the core that recipes use (`scripts/recipes/_lib.sh` and
    `_media.sh`) take the lock, and the changes they make go through the helper of JR28.
    - A change helper takes the lock at its entry, also when it then changes nothing (M).
    - An install of an app that runs inside Docker holds the instance `docker` from its first change to its end (M).
    - The domain controller recipe in hobnix/official calls the core's `recipe_rebuild` when there is one, else `rebuild.sh` as before (M).
    - Written for this amendment and not asked: `recipe_rebuild`, which any recipe that rebuilds the server itself calls, frees the
      instance locks that this recipe process took, never inherited ones, and then rebuilds. The next change helper takes its lock again.
      A version of the domain controller recipe that does not call it is refused at its rebuild.
    - Written for this amendment and not asked: `recipe_instances` takes a named set of instances at once, for a recipe that wants that.
      No recipe has to (JR31).
    - Written for this amendment and not asked: a busy instance is refused with the code `instance.busy` and the name of the holder. After
      an earlier take, or while a lock is inherited, the refusal also says that what was done so far stays (JR31). A run with `--dry-run`
      or `--check` takes nothing.
    - When that refusal comes is as for other takes (N7). A person is refused at once, and so is every take while the recipe already
      holds an instance lock. A caller marked as a timer (`HS_CALLER=timer`) that holds none yet waits first, up to 1800 seconds; during
      a pool change it is refused without waiting. The app auto-update does not come to that wait: it holds the app's existing instances
      while the recipe runs.
    - **JR34 for recipes:** an install from the web holds no instance lock while its job rebuilds. The lock belongs to the recipe's own
      process, and the job's only rebuild for a recipe (the step that meets its needs) runs before the recipe. So the install job itself
      takes no instance lock; one that it held would refuse its own recipe, which runs as a separate job. Each phase of a recipe with
      phases is a job of its own, so the lock is free between two phases.
    - Not covered by this step: commands that do not take the lock yet, and changes that a recipe makes itself without the helpers.

    (Per helper: with the instance held by another job, a person's run is refused and has changed nothing; with the instance free it holds
    it until the recipe ends. For each command that takes the lock, a recipe that waits at a question makes that command refuse or skip the instance.)
37. **JR37. How `hs ct` takes its instance locks.** `scripts/manage-ct.sh` takes the lock of the instance it changes, and its changes go
    through the helper of JR28.
    - `hs ct <instance> remove` takes the lock before it asks for the typed name (O).
    - Update all, started from the web, starts also when one instance is held by another job: that one fails and names the job, the others are
      updated. This narrows N3 for update all (O).
    - Update all started from a terminal as a background job behaves like update all from the web (P).
    - `hs ct <instance> update` holds the lock until it is done, through the software update inside the instance, not only around the
      snapshot (O).
    - Written for this amendment and not asked: every change takes the lock before its first question to Incus, a create the lock of the new
      name. A list, a read and a run with `--dry-run` take nothing. The changes that `mac.sh` and `create-share.sh` make run under this lock
      when `manage-ct.sh` starts them; those two do not check it yet.
      *Since JR38 (2026-12-01) those two check it too.*
    - Written for this amendment and not asked: a word that cannot be the name of an instance is not locked. When there is no such instance
      the answer is the one from before; when Incus answers for it anyway, the change is refused.
    - Written for this amendment and not asked: a caller that set `HS_CALLER` (a job, the web) gets the refusal lines with the code
      `instance.busy`; without it a person reads one failure line that names the holder.
    - Written for this amendment and not asked: for every other change from the web, N3 is built like this. `ct-change.sh start` asks for the
      lock before it starts the job, keeps nothing, and the job takes the lock itself. The job of a create that also attaches storage holds
      the new name from before the create until the last attachment, because these are separate runs of `manage-ct.sh`.
    - Written for this amendment and not asked: update all holds one instance at a time, for the time of its update, also when it is started
      in a terminal. It takes that lock itself, around its two looks at the snapshots too. For a busy instance it runs nothing, and its result
      says that this run made no snapshot of it and names the holder, so a snapshot that the holder makes is not shown as one of this run.
    - Written for this amendment and not asked: N3 also holds for `hs ct <instance> update` that a person starts at a terminal as a
      background job. The command asks for the lock after the person has said yes, keeps nothing and starts no job when it is refused.

    (Written for this amendment and not asked. Per changing subcommand: with the instance held by another job, and by an install that waits at
    a question, it is refused before it asks Incus anything and changes nothing; its dry run then prints the same bytes as with a free
    instance; with the instance free every change it makes, and every script it starts that changes one, runs under the lock, which is free
    afterwards. A delete is locked while it waits for the name. A request from the web for a held instance is refused and starts no job; its
    plan still works. Update all with one held instance starts, from the web and as a background job from a terminal, fails for that one and
    updates the others; also with a snapshot that appears meanwhile, it lists none for that one and names the holder. At a terminal,
    `hs ct <instance> update` as a background job starts none for a held instance. The job of a create holds the new name between its runs.)
38. **JR38. How `hs mac` and `hs share add` take their instance locks.** `scripts/mac.sh` and `scripts/create-share.sh` take the lock of
    each instance they change, and their changes go through the helper of JR28.
    - Pin MACs from the web with one instance busy pins the others. The result is a failure that names the busy instance and the change that
      holds it. This narrows N3 for this button (Q).
    - `mac.sh` takes a lock only for an instance whose address still has to be pinned: it reads first without a lock and reads again under
      the lock before it pins (Q).
    - The nightly run (`hs-mac`) with several busy instances has one limit of 30 minutes for the whole run. At the end it names every
      instance that is still busy and fails (Q).
    - Written for this amendment and not asked: `mac.sh` locks one instance at a time. It asks for each without waiting, so a busy one does
      not stop the others; only a caller marked as a timer then waits for the busy ones, and only when it holds no instance lock (JR31). The
      30 minutes begin after the first round. At a terminal the run pins the others and ends with one failure line that names every busy
      instance; a caller that set `HS_CALLER` gets the refusal lines with the code `instance.busy`. Pin MACs from the web answers
      `admin.pin-failed` with that reason.
    - Follows from earlier rules, not asked (JR14, N6): during a pool change the nightly run still pins the free instances and leaves a busy
      one to its next run, without a failure.
    - Follows from earlier rules, not asked (N3, as in JR37): a request from the web to add a share that is mounted into a held instance is
      refused before a job starts. The request keeps no lock and the job takes it itself. This is only for the add that names an instance.
    - Follows from earlier rules, not asked: `create-share.sh` with `--ct` takes the lock before its first question to Incus, so before it
      makes a dataset or a folder or changes anything else. Without `--ct` it changes no instance and takes nothing. It takes no storage lock
      in this step.
    - Follows from earlier rules, not asked (as for the container drill and the health check): a switch neither stops nor restarts a running
      `hs-mac` (`restartIfChanged = false`), because the run can wait for an instance lock.
    - Not covered by this step: an install that calls `mac.sh` for an instance that it has not locked can be refused there after it has
      changed things, and a caller that throws away the output of `mac.sh` loses the refusal lines.

    (Written for this amendment and not asked. With the instance held by another job, and by an install that waits at a question,
    `mac.sh` pins nothing on it and `create-share.sh --ct` is refused before it asks Incus anything and makes nothing; with the instance
    free every change runs under its lock, also under the lock of a caller, and the lock is free afterwards. A pinned instance and one
    without a MAC are not locked. With two instances that stay busy the timer fails after one limit and names both; one that is freed in
    time is pinned. A request from the web to add a share into a held instance starts no job; its plan still works.)
39. **JR39. The storage lock in one library, and the order checked** (#1339, step W15a).
    Decided by the owner on 2026-12-01 (https://github.com/hobnix/core/issues/1339#issuecomment-7317793873):
    - Every command takes the storage lock first, then all the instance locks it changes, all before its first change (JR10). Four pull
      requests build this; this is the first, and it adds no instance lock.
    - The share commands that took `/run/hs-bulk.lock` themselves now take it through `bulk_lock_wait` of `scripts/lib/bulklock.sh`, with
      the same waits, texts and exit codes: `share-delete.sh`, `manage-shares.sh` (rename), `share-cleanup.sh`, `share-purge.sh`,
      `share-undelete.sh` and the subshell of `share-parity.sh` (120 seconds, its warning, exit 3). A script started by a holder of the
      storage lock then does not wait for it ([source](../../scripts/lib/bulklock.sh)).
    - The lock library refuses a take in the wrong order: the storage lock asked for while the process holds an instance lock, the lock
      over all instances included, and not the storage lock. The refusal is `instance.lock-order`
      ([source](../../scripts/lib/ilock.sh), `ilock_check_storage_order`).
    - Written for this amendment and not asked: all three takes (`bulk_lock_wait`, `bulk_lock_job`, `bulk_lock_admin`) make the check. A
      process counts as holding the storage lock when any of its descriptors, its own or inherited, holds that lock exclusively, whatever
      call or script took it; so a nested pool change or job under a holder is not refused for its order and meets the lock as before.
      This was the author's choice, not the owner's.
    - Written for this amendment and not asked: no existing path was found that holds an instance lock and then takes the storage lock
      (a search of the scripts and of hobnix/official, not a proof). The raw takes of `cache-mover.sh` (no waiting) and of `fm.sh` are
      not library calls and are not checked. The JR13 note is not part of this step.
    - Written for this amendment and not asked: the descriptor of the storage lock is the same as before (fd 9); the only new thing a
      child gets is `HS_BULK_HELD`. `share-parity.sh` still starts `bulk-mount.sh` with that descriptor closed.
    - Written for this amendment and not asked: the order is checked in the shell of the caller, so a refusal is the job's code; in
      `share-parity.sh` before its subshell, so that it ends the command and is not taken for a busy lock.

    (Tests: `tests/share-lock.sh` (a script started by a holder does not wait, also share-delete into manage-shares; on its own each
    takes the lock; a busy lock gives the same wait, text and exit code; nothing that stays running keeps the lock) and `tests/ilock.sh`
    (instance then storage is refused, storage then instance is allowed).)
40. **JR40. How app remove and clean-up take their locks** (#1339, step W15).
    Decided by the owner on 2026-12-01 (https://github.com/hobnix/core/issues/1339#issuecomment-7317793873): every command takes the
    storage lock first, then the locks of all instances it changes, before its first change; if one is busy nothing changes. A busy storage
    lock at the start of a job does not refuse it: the job waits for it as before, up to 10 minutes.
    - `apps-remove.sh run` (also for an app without a ledger) and `apps-recover.sh run cleanup` take the storage lock (`bulk_lock_wait 600`,
      with the text that `share-delete.sh` gave) when a share on a data pool is to be deleted, then the instances: the containers of the
      ledger that are to be removed and, with `--delete-data`, every instance that mounts a share to be removed. The set is computed by
      `scripts/lib/created-remove.sh` from the ledger and the mounts by `share_mounts` of `scripts/lib/sharepath.sh` (the test of
      `share-delete.sh`: the folder itself or a folder inside it). What `created-remove.sh` changes in an instance goes through `ict`.
    - `start` (from the web or as a background job) asks for the instance locks before the job starts, keeps nothing (N3, as `ct-change.sh`).
      It does not ask for the storage lock.
    - `share-delete.sh` is not changed in this step: it runs under the inherited locks, and its own take of the storage lock and the
      take in `manage-shares.sh` find the lock held.
    - Written for this amendment and not asked: the list is read, locked and read again under the locks. A mount that appeared meanwhile is
      a late take (`ilock_hold --try`, never waited for), refused when busy with the plain `instance.busy`, as `share-delete.sh` does for
      such a mount (JR41), with nothing changed yet. An instance of the ledger that is back after the second read (Incus could not be
      asked then) is not locked: its line is left alone with a warning, and the run ends as one that could not remove everything. The
      owner's decisions do not mention this.
    - Written for this amendment and not asked: a share is on the data pool when its pool has the role `data`, the test that
      `manage-shares.sh` makes before its own take, not by the name of a folder. A share that Samba does not know has no mounts and takes
      no lock; `share-delete.sh` refuses it as before.
    - Written for this amendment and not asked: when the second read finds a share on a data pool that the first did not, the run ends
      before its first change ("run it again"): the storage lock cannot be taken once an instance is held (JR39).
    - Written for this amendment and not asked: only ledger lines whose action is `remove` count. A container that is gone, a share that
      is kept or a volume (no instance, JR27) is not locked. The lock is taken before the first line, so also for the service and the
      fixed address that come first.
    - Written for this amendment and not asked: a person at a terminal who calls the `run` form is refused at once for a busy instance,
      with one failure line (a job gets the refusal lines and its record the code); a timer waits (N7), as for the other commands.

    (Tests: `tests/apps-remove-lock.sh` and `tests/apps-change.sh`. Per command (remove with the ledger, remove without one, clean-up):
    with an instance held by another process it is refused with `instance.busy`, the fake Incus logs no change and the ledger is as it
    was; with all free every change of an instance has `HS_ILOCK_VIA` and the locks are free afterwards; with `--delete-data` and a mount
    in a second held instance it is refused before the first line; with the storage lock held nothing changes and no instance lock is
    taken until it is free; a mount that appears at the second read is locked or refused with `instance.busy`; a share on a data pool
    that only the second read finds ends the run before its first line; an instance that is back after the second read is left alone;
    the `run` form at a terminal gives one failure line; a data pool that is called fast takes the storage
    lock and an apps pool does not; a request from the web for a held instance starts no job.)
41. **JR41. How `hs sys shares delete` takes its locks** (#1339, step W16).
    Decided by the owner on 2026-12-01 (https://github.com/hobnix/core/issues/1339#issuecomment-7317793873): the storage lock first, then
    the locks of every instance the command changes, all before its first change; a busy instance refuses and nothing is changed; a busy
    storage lock is waited for as before (up to 10 minutes); only busy instances are refused before a job starts.
    - `scripts/share-delete.sh` takes the storage lock (`bulk_lock_wait 600`, same text) for a share on a data pool (the test of
      `manage-shares.sh --rename`: `share_pool_role` of the share's pool is `data`), in the normal path and in
      the path of a folder that is gone, then holds all instances that mount the share or a folder in it (sorted, inherited when a parent
      such as app remove holds them), then removes the devices through `ict`. `--dry-run` takes nothing and prints the same bytes.
    - The request from the web (`share-change.sh start delete`) checks those instances before the job starts (N3, as in JR37): take and
      release, nothing is kept, the job takes the locks itself.
    - Written for this amendment and not asked: the mounts are read again under the lock (read, take, read again). A name that appeared
      meanwhile is taken without waiting and refused when busy, nothing changed yet. This was the author's choice, not the owner's.
    - Written for this amendment and not asked: that refusal is `instance.busy`, as for the first take (the instances are asked for with
      `--try`), not the order refusal `instance.lock-order` that a late take would give.
    - Written for this amendment and not asked: a share that is not on a data pool takes no storage lock, as before; the instance locks
      are taken for it. The pool of a share is not told by its folder name but by its pool, so a data pool called `fast` takes the lock.
    - Written for this amendment and not asked: the "is the folder back" check of the gone path sits under the storage lock, so it runs
      only for a share on a data pool, as it did.
    - Written for this amendment and not asked: the start check reads the instances from the dry run of the delete (the lines `incus config
      device remove <instance> <device>`), so that the web and the job read one list. A share that mounts no instance checks none.
    - Not changed: `manage-shares.sh --rename`, called under these locks, takes the storage lock again through the library (JR39) and holds
      no instance lock of its own in this step.

    (Tests: `tests/share-delete.sh`: a held mount refuses before the first detach, rename or Samba change and keeps nothing; free, every
    change comes through `ict` with the instance locked and the locks are free afterwards; a mount that appears under the lock and is held
    refuses; a held storage lock delays everything until it is free; the dry run takes no lock; a start from the web with a held mount
    starts no job and its plan still works.)
42. **JR42. How a share rename and the upload cache take their instance locks** (#1339, step W17).
    Decided by the owner on 2026-12-01 (https://github.com/hobnix/core/issues/1339#issuecomment-7317793873), as for JR39: the storage lock
    first, then the locks of all instances the command changes, all before its first change.
    - `hs share <share> rename` (`manage-shares.sh`) takes the storage lock as before (a share on the data pool), then the lock of every
      instance that has the folder mounted, then moves the folder. Its device change and its restart go through the helper of JR28. A
      share that takes no storage lock takes the instance locks at the same place.
    - `hs share <share> cache on|off` (`share-cache.sh`) with `--restart` takes the lock of the running instances that have the share
      mounted, after the dry run and before the first change. The restart goes through the helper of JR28.
    - Written for this amendment and not asked: both read the list of instances again under the lock. A name that appeared meanwhile is
      a late take (JR31): it is not waited for, and when it is busy the command is refused with nothing changed yet. A name that went
      away stays locked until the end.
    - Written for this amendment and not asked: a busy instance gives the same refusal (`instance.busy`) whether it was in the first
      list or appeared under the lock (the take uses `--try`, as the share delete of JR41), not the order refusal of a late take. A
      person at the terminal reads it as one failure line; a caller with `HS_CALLER` set (the web, a job) gets the refusal lines.
    - Written for this amendment and not asked: the mount script (`bulk-mount.sh`, which starts mergerfs) and the cache mover are
      started through `ilock_detach`, so that what they leave running holds no lock. The mover takes the storage lock itself, without
      waiting, as before. Only the cache commands start them.
    - Written for this amendment and not asked: without `--restart` the cache commands take no instance lock, because they change no
      instance (the person is told to restart the instances by hand).
    - Follows from earlier rules, not asked (N3, as in JR37 and JR38): a request from the web to rename a share or switch its cache
      is refused before a job starts when an instance that mounts it is being changed now. The request keeps no lock; the job takes it
      itself. Its plan still works.
    - Written for this amendment and not asked: that check reads the instances from the mounts list of `share-overview.sh`, which also
      names an instance that mounts only a folder inside the share, and for the cache also one that is stopped. The job locks only the
      instances it changes, so the request is refused in a few cases where the job would not have been.
    - Written for this amendment and not asked: `share-cache.sh` has a new test knob `HS_CACHE_ROOT` (the cache folder) and, like
      `share-parity.sh`, `HS_BULK_MOUNT`, and `HS_CACHE_MOVER` for the mover.

    (Tests: `tests/share-rename-cache-lock.sh`: with a user held by another command each command is refused before any change (no folder,
    Samba entry, device, restart, cache marker or mount script); free, every change runs under the lock of its instance and through the
    helper, and the locks are free afterwards, also under the locks of a caller; a user that appears after the first look is locked too,
    or refuses as busy; the terminal reads one failure line and a job the refusal lines; the mount script and the mover have no lock descriptor and nothing in their environment, and what they leave
    running holds none; a request from the web is refused before its job. `tests/shares-ui.sh` counts the second read and checks the failure line of a busy rename.)

## What changes in older records on acceptance

The text of these records is not edited. The Status lines of ADR 0004, 0018, 0034 and 0036 point here.

| Record | Change on acceptance |
|---|---|
| 0004 The job record | Decision 1: the record stays one JSON file with mode 0644; new job details are in a second file that only root can read (JR4, N4). Decision 2: core jobs get another unit name (JR2, JR3); shell jobs keep the old one. The Consequences line "the record says cancelled before the unit is stopped" is reversed, for every job (JR18). Decision 5 says that a cancel request is a separate file `<id>.cancel` which the writer folds into the record; today's writers have no such file and write the record under its lock, and the request goes into the `cancel` key the same way (N4). |
| 0018 Interactive recipe runs | A run that got no answer shows as cancelled only after it has stopped (JR18). Added: a job does not wait for input while it holds a storage lock (JR22). Rules 7 and 10 stay. |
| 0034 The job system | Open point 1 is answered by JR23, except what open point 6 here names. Open point 2 is answered by JR20. Open point 7 is answered for the shared lock and the locks of items by JR6 to JR10 and JR12; other lock files stay open. Open point 4 stays open until the tests of JR16 have run. The Planned items: the table above. |
| 0036 Operations and system access | OP5 and open point 4 ("which lock files the core owns"): JR6 to JR10 and JR12. OP9 and OP12 say that the job record holds the stored plan and `after_interrupt`: new (N4): on today's job files these are in the file of JR4 and the record gets no key for them. |

## Consequences

- Easier: the runner can be built on today's files before #1340; a core change has one place for facts, locks, cancel and record; a full or damaged
  disk has a written behaviour instead of a job without a record.
- Harder: two kinds of job exist side by side, and job details are in a second file; a core job that can never stop cannot be stopped from the page;
  with JR20, a server whose job directory cannot be written refuses every normal change that is a job; the cancel pollers, the three stop paths and
  `recipe-orchestrate.sh` change with JR18; `hs_job` stops being best effort, and every repair action, on each of its start paths, has to be
  told apart from a normal change.
- A core change for a kind of item waits for the work on every old command that changes that kind (JR12), ZFS pool commands included (JR9).
- With JR19, something hanging that today's wider check counts (a backup service, for example) blocks `hs reboot` and `hs shutdown`; the power button
  and `systemctl reboot` stay. `power.sh`, its help line in `registry.tsv`, `tests/power.sh` and the changelog change.
- Instance start and stop, the first change (JR24), waits for the tests of today's behaviour, for the instance lock in every old command that
  changes an instance and for a release of the updated recipes.
- `health-check.sh` changes for JR25: today it skips the automatic pause once the paused list is not empty, so it would never try the skipped
  instances again.
- Follow-up: the pull requests of #1339; the test of JR4 before the new file is used and the tests of JR16 before the first password; hardware test
  steps in the tracker.

## Open points

Where a rule collides with the work, ADR 0035 allows no exception: the owner decides on the rule, the order or the scope.

1. **A holder without a job.** A shell change run in a terminal can hold the shared lock, and with JR12 a lock of an item, and has no job and no
   record, so JR6 "names the job in the way" has no job to name. JR13 speaks of the shared lock and the name of a job only; whether a note is written
   for a lock of an item that a shell command holds is not said either. JR25 has the pause, unlock and a refused change name a job, the install job
   among them; an install in a terminal that is no job has none to name.
2. **Old commands and the locks.** How an old command that is no job takes the locks of JR12 is not decided: its order beside JR10, and whether it
   waits or refuses (today a person's command waits 60 or 600 seconds, Context).
3. **The other lock files** under `scripts/`: which of them the core takes over and their place in the order are not decided. An old command that
   changes a kind of item uses the item's lock (JR12); what becomes of another lock it holds today is open too. Whether any run holds two of them at
   once was not traced.
4. **Who sees the new job details.** Only root can read the file of JR4. Which of its content the job pages and `hs sys jobs record` show, and to
   which role, is not decided. In the jobs directory the file is in the host backup like the rest of `/var/lib/hs` (Context); no answer says whether
   it should be.
5. **When nothing can be written.** The unit of a core job reads what it was asked to do from the file of JR4. How a repair action that is a core job
   gets this when no file can be written (JR20) is not answered. Nor is it said how a refusal of JR19 learns the current step of a core job
   from units and locks (JR19) when the stored status is old or cannot be read.
6. **Presence and long jobs.** *Answered 2026-12-10 under JR23.* What "has a web page or terminal open" means (JR23) and how the core learns it is not decided and was not looked up.
   No rule says when a push is sent for a failed job that is long (JR23) and neither scheduled nor destructive.
7. **Changes that are not jobs.** Many shell changes run in the caller without `hs_job` (see the table in Context; also `token-change.sh`, ADR 0034).
   Whether JR20 refuses them, where there is no job status to save, is not answered.
8. **Changes to an instance that these rules may not reach.** JR24 waits for the release of the updated recipes; no answer says what holds on a server
   that still has an older recipe installed, or for a recipe that does not come from hobnix/recipes. Nothing is said about changes made outside
   Hobnix (the `incus` command, the Incus web page), which take no lock of Hobnix.
9. **A pool change beside an instance change.** Nothing in these rules stops a ZFS pool change, such as the export or destroy of the pool that holds
   an instance's storage, beside a change of that instance: the two take different locks. To be decided before pool changes move to the core.
10. **Not checked:** how the pinned systemd handles `LoadCredential` (whether the unit keeps its copy after the original is removed, cleanup after a
   failed start; JR16 tests it first); how `v0.14.1` behaves beside the file of JR4 (read only; JR4 tests it first)
    and beside a `cancel` key on a job that still runs (N4, read only); whether a restore keeps that
   file's mode and owner; whether servers have swap; whether a transient unit survives `nixos-rebuild switch`; the cost of one unit per quick
   change; `jobs-answer.sh` and the web's job code; whether a ZFS pool change takes the bulk lock on a path not read here; the scripts that JR24
    names and the counts it gives (taken from the third comment, not checked for this record).
11. Not tested on hardware yet.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- A terminal command can hold a lock without being a job. What does a refusal name? **Decided:** Every lock holder writes a note: command, process id, start time. The refusal names that.
- How do old commands take the new locks? **Decided:** Same order as job locks, and they keep waiting as they do today.
- What happens to the other lock files? **Decided:** Leave each until its command is ported. First trace whether any run holds two.
- Who sees the new job details, and are they backed up? **Decided:** Admin only at first. Back them up only after checking that the file holds no secret.
- Repair jobs when no file can be written. **Decided:** Pass non-secret inputs as unit arguments.
- Changes that are not jobs, when no status can be saved. **Decided:** Keep the refusal rule to jobs. Other changes come under it when they become jobs.
- Older recipes and changes made directly with incus. **Decided:** Show 'update this recipe' for old ones. Changes outside Hobnix are out of scope.
- A pool export or destroy beside an instance change. **Decided:** A pool change takes the lock of every instance on that pool, and is refused if one is held. Decide before pool changes move to the core.

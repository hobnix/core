# 0043: Job records move into history.db in steps: finished jobs first, then the readers, then the files

Status: Accepted (2026-12-13) by the owner, as written ("lets go with the recommendations"), including the answers proposed to the two open points: the files of ended jobs are renamed to `.json.moved`, not removed, and the web interface keeps reading `sys jobs records` through `hs`.
Issue: hobnix/core#1340 (the last open item of it). Related: ADR 0004 (decision 1: one JSON file per job), 0034 (Decided 3), 0038 (JR1, JR4, JR20),
0041, 0042 (item 3a to 3c). Not built, measured or run on a server. Not tested on hardware yet.

This record was a proposal for the owner and is accepted now. It changes no rule of an accepted record; where it touches one it says so. The steps are small pull
requests and none of them sets `historyStore`.

## Context
- ADR 0042 moved the events, and #1629 and #1633 copy the finished job records into `history.db` (`hobnix history move`). The files stay: the
  readers and the shell writer still use them. ADR 0038 JR1 says the job code works on the files behind **one layer** that is swapped for the
  database later; that layer is `hobnix_core::jobs::Store`.
- Who writes a record file today: the Rust `Store` (core jobs, the runner, reconcile, the monitor of `hobnixd`); `hobnix job-record` for shell jobs
  (`hs_job` through `scripts/lib/job.sh`), with `scripts/job-record.py` as the fallback where there is no binary. Every writer takes the lock of the
  record and writes the file whole, atomically.
- Who reads the files without the core: `scripts/job-records.py` (the list behind `hs sys jobs records`, `record`, `children`), and four scripts that
  scan the folder themselves: `apps-change.sh` (finds the last job of an app), `apps-recover.sh`, `job-failure-push.sh` and `lib/job-guard.sh`
  (it reads the `.details` files only). `lib/refuse-code.sh` writes a small `<id>.code` file the final write picks up.
- A job that is running changes its record often (step, progress, a question). ADR 0042 item 3b already decided: progress stays on the live
  record and reaches `history.db` on a change of state and at the end.
- The `.details` file of JR4 (input, plan, request id, only root can read it) is not a record and does not move.

## Decision (proposed)
1. **A job that is running stays a file; a job that has ended is a row.** The record file of a job is its live state, as ADR 0038 JR1 and ADR 0042
   3b say. When a job reaches `ok`, `failed`, `cancelled`, `interrupted` or `skipped`, the final write of the `Store` also writes its row and its day
   total to `history.db`, in one transaction (the function of #1629 for one record). With `historyStore = state` nothing changes.
2. **The file stays at first (step S1), so nothing can be lost.** While the files and the rows both exist, the file is the truth and a row that cannot
   be written (a full or damaged `history.db`) does not fail the job and does not stop the file write: a line goes to the journal (it is the case of
   JR20, "the job status cannot be saved", and follows its rule: a running job is not stopped by it). The next `hobnix history move` and the start
   of `hobnixd` take what was missed, because the import takes every finished file that is not a row yet (#1629).
3. **One reader for everyone (step S2).** `sys jobs records`, `record` and `children` are answered by the core from the live files and the rows
   together (ids are unique across both, a row wins), with the same columns and the same JSON as today (`record` is stored whole). The four scripts
   that scan the folder (`apps-change.sh`, `apps-recover.sh`, `job-failure-push.sh`, and `job-records.py` itself as the fallback for
   `historyStore = state`) ask `hs sys jobs ...` instead of opening files. Review rule for S2: no script outside the core opens `*.json` of the job
   folder.
4. **The files of ended jobs go last (step S3)**, and only when `historyStore = history` and the row is there: the file is renamed to
   `<id>.json.moved`, as ADR 0042 3c says, and removed after one release (migration map: "after the records moved and one release"). The retention of
   records by 200 files or 30 days (ADR 0004 rule 8) stops for them; the age limits of `history.db` (plan 6.2) apply. The shell fallback keeps
   writing a file where there is no binary, and the import takes it.
5. **The way back.** `hs history back` also writes `<id>.json` for every row that has no file, from the stored whole record, so that a server on
   `historyStore = state` reads all its jobs again; `.moved` files are renamed back.
6. **What does not change:** the lock of a record, the `.details` file, the `.cancel` and `.code` files, the job events (ADR 0040), the unit names, and
   the JSON that `hs sys jobs record` prints.

## Consequences
- Easier: one place for filtering and counting jobs; history that lasts years; the daily totals are exact.
- Harder: for the time of S1 to S3 a record can be a file, a row or both; the readers must treat both, and a test per case is needed (a job that
  runs, one that ended in the file only, in both, in the row only).
- Follows, each a pull request with its own tests and a hardware step: S1 the sink in the final write of the `Store` and of `hobnix job-record`; S2 the
  reader and the four scripts; S3 the rename and the retention; S4 `hs history back` for jobs.

## Open points (for the owner)
- Whether the files of ended jobs are renamed (proposed) or removed at S3. Renaming keeps one release in which a rollback to the release before
  still finds them.
- Whether the web interface may keep reading `sys jobs records` through `hs` (proposed: yes, the contract does not change) or later reads the
  database through `hobnix-web` directly (ADR 0037, not part of this record).

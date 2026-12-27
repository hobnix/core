# 0042: history.db: how events and job records move, and what the owner must confirm first

Status: Accepted (2026-12-11) by the owner: items 1 to 4 of the Proposal as written ("yes to all four"; the owner's answer to the questions on #1340). The numbers in the retention table stay starting values.
Issue: hobnix/core#1340 (step P2 of docs/PLAN-core-daemon.md). Related: ADR 0004, 0005, 0034 (Decided 3 to 6, Planned 15, Open point 3), 0038, 0040,
docs/PLAN-core-daemon-migration.md rows `state.db events, rollups` and `/var/lib/hs/jobs/<id>.json`. Not built, measured or run on a server.
Not tested on hardware yet.

## Context
ADR 0034 was accepted on 2026-11-26 without confirming any Planned item or Open point. Issue #1340 names three as blocking:
Planned 15 (history details), Open point 3 (bash paths without the binary, write load of progress, moving existing records) and Open point 6
(the plan calls the history rules both "planned" and "decided"). Owner comment of 2026-11-27: the measurement tables stay in `state.db`; P2 moves events,
job records and their daily totals to `history.db`; `state.db` also needs a safe SQLite backup.

Today: events are `state.db` table `events` (scripts/state-db.py, `SCHEMA_VERSION`; Python and the Rust writer, rust/hobnix-core/src/db.rs, both
write it). Job records are one JSON file each in `/var/lib/hs/jobs/`, written by Rust (rust/hobnix-core/src/jobs) and by `hs_job` / `job-record.py`.
Progress writes are rate limited (jobs/report.rs).

## Decision (owner confirmed 2026-12-11)
Each item says what is proposed; "Owner decides" marks what only the owner can settle.

1. **Open point 6.** Treat the retention table of plan 6.2 and ADR 0034 Decided 5 as **decided**, as starting values. The plan text is corrected in
   the same PR as the first code step. *Owner decides.*
2. **Planned 15, split in two.**
   a. Needed for P2: typed fields (operation, target, person, source, parent job, times, result, error code), stable target ids, daily totals written in
      the transaction that saves the job result, the stored event class.
   b. Later, own issues: combining repeats of an important event, the per-package limit of `important` rows, install/update disclosure, an admin lowering a
      class. They do not change the schema of a), because the class and a count column are already there.
   *Owner decides whether b) may wait.*
3. **Open point 3.**
   a. *Bash paths without the binary:* `hs_job` and `job-record.py` keep writing the JSON file during the transition. The core imports a file into
      `history.db` when it finds it (at start and when poked). Rust-run jobs write `history.db` only. After one release the shell path calls the core
      or `hs sys` row and the files go (migration map: "after the records moved and one release").
   b. *Write load of progress:* progress and step updates stay on the live record (rate limited as today) and reach `history.db` only on a state change
      and at the end. A crash loses at most the last progress value.
   c. *Moving existing records:* one resumable import, run once by the core, in one transaction per batch, record file renamed to `<id>.json.moved` only
      after commit. Event ids are copied as they are; `sqlite_sequence` is set above the highest id so an id is never reused.
   *Owner decides, mainly a) and b).*
4. **Way back.** The old tables and files stay untouched for one release. A setting `historyStore = state|history` (default `state` until the import
   is verified on hardware) selects the writer; going back re-exports rows newer than the move into the old places. Both directions are tested with
   a fixture database.
5. **Backup.** `history.db` and `state.db` are copied with SQLite's online backup (`VACUUM INTO` or the backup API), not as files, into the backup
   staging directory; restore is tested on a copy.
6. **Steps, one PR each:** (1) schema and an empty `history.db` with open/refuse-newer rules; (2) event writer and reader behind the setting, import of
   events with ids kept; (3) job records and daily totals; (4) retention and housekeeping; (5) backup and restore; (6) the old paths removed after a release.

## Consequences
Code starts only after the owner has answered items 1 to 3. Steps 2 to 4 each add tests for the move and for the way back.

## Open points
- Whether the shell path should call the core instead of writing files (item 3a), which depends on ADR 0038 and 0041.
- Where the measurement tables live later (#1380).

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- Should the shell path call the core instead of writing files? **Decided:** Yes, as each part is ported.

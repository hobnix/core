# 0040: Core jobs send the same job events as shell jobs

Status: Accepted (2026-12-27) by the owner.
Issue: hobnix/core#1565. Related: ADR 0005 (rule 9), 0038 (decision table, row "The job code does record and `job.*` events for every
operation", left open there).

## Context
Shell jobs write their record and send `job.*` events from `hs_job` (scripts/lib/job.sh, scripts/job-record.py). Until #1565, jobs that the
Rust core starts (rust/hobnix-core/src/runner) wrote their record but sent no `job.*` events; clients followed them only through the record
and the `reads:jobs-records` change counter. ADR 0038 left open whether the job code sends events for every operation. ADR 0038 is accepted
and stays unchanged; this record answers that one open row.

## Decision
1. A core job sends the same `job.*` events as a shell job: the same kinds, subject, text, level and payload fields, including the record
   `key`. One fixture (tests/fixtures/job-events.tsv) is checked against both writers.
2. Each event is sent only after the record write it reports has succeeded; the end event follows the state the record actually ended in.
   A job that fails after a stop request was honoured ends `cancelled` and sends `job.cancelled`, as a shell job does.
3. A core job refused before it runs sends `job.failed`; no new event kind is added.
4. A job that never started, or whose start was cut off, sends `job.failed` without an `exit` field. Reconcile sends `job.failed` for a cut-off
   core start it ends `failed`, and `job.interrupted` for the records it ends `interrupted`.
5. A stop sends exactly one `job.cancelled`: for a core job the core sends it; the shell path sends it only for shell jobs.

## Consequences
- The web and other clients follow shell and core jobs the same way; the record stays the source of truth and the events report it.
- A new end state or event kind must change both writers and the shared fixture in the same pull request.
- Follows: none; built in #1565.

## Open points
- Where the core sends events once the daemon exists (ADR 0033); today it uses the same writer as the shell path.

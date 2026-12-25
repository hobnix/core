# 0052: The agents capability: a deterministic orchestrator with one store, run by a timer

Status: Proposed
Issue: hobnix/core#1539 (epic #1370, milestone "0.15.1 — Hobnix Agents"). Related: ADR 0053 (Claude Code runtime), 0054 (GitHub), 0055 (task VM);
ADR 0031 (Rust extensions), 0036 and 0045 (operations), 0038 (job runner), 0039 (Core API contract).

A design record. Nothing is built or run. Not tested on hardware yet.

## Context
A person labels a GitHub issue; a Claude Code session implements it in its own VM, asks when it needs a decision and opens a pull request,
while other tasks go on. The orchestrator uses no model: discovery, claiming, scheduling, state and recovery are plain code. **It never
merges, releases or tags: a person merges.**

What the code allows today (read on `develop`):

- A package service runs as an unprivileged user, never calls `hs` and has no host-command call (ADR 0031, decisions 4 and 7), so it cannot
  manage Incus VMs. A command row runs as root unless it is confined.
- A package change can be an operation run as a job (ADR 0045 O1 to O9). Job records are kept for years (ADR 0034).
- Package secrets (#1125) are not built and have no accepted record.

`docs/PLAN-autopilot.md` is **stale**. Its header plans milestone 0.15, its note of 2026-11-28 says 0.16; the work is now in 0.15.1 (#1370).
It also has a fresh run per step, one job at a time and the label `agent:ok`, all replaced on 2026-12-03 (#1370), and a later step that merges
small changes automatically, which this record does not allow. #1370 asks for `docs/PLAN-agents.md` to replace it. That file is not written
here: it is built from ADR 0052 to 0055 once the owner has decided them.

## Decision (proposed)

### Process
1. **A1. A tick, no daemon.** A systemd timer of the package runs `tick` every 2 minutes (setting). One tick at a time (a lock in the state
   directory; a second tick exits). A tick reconciles, takes at most one next step per task and exits. It never waits on Claude or a build.
2. **A2. A tick is not a job.** It writes no job record (720 a day would bury the history). `pause`, `resume`, `cancel` and `retry` are
   operations of ADR 0045 with `role = admin`; they write the wanted state to the store, and the next tick acts on it.
3. **A3. Every step can run twice.** Before an outside effect the store records the intent. The effect has a name derived from the task: VM
   `agent-t<id>`, branch `agent/<issue>-<slug>`, a hidden marker in each comment, the head branch of the pull request. Each step first looks
   for that name and only then creates.

### Store
4. **A4. One SQLite file** in the package's state directory, mode 0600, root only. It is the truth; labels and comments are a view of it. A
   claim is one transaction, and a unique index allows one task that is not `done` or `cancelled` per (forge, repository, issue). A schema
   number is in the file; a newer number than the program knows stops the tick with a health problem.
5. **A5. The store holds no secret** and no login. It holds untrusted text (questions, answers, events), length-limited.

### Data
6. **A6. Records.**
   - `Task`: id, forge, repository, issue, state, priority, dependencies, scope (paths), approved-text hash, base commit, branch, pull
     request, attempts, fix rounds, created, started, finished.
   - `Session`: id, task, runtime (`claude-code`), runtime session id, VM, workspace path, state, started, active time, last event, event
     file offset, handoff summary.
   - `Question`: id `q-<issue>-<n>`, task, session, text, options, comment id, asked, answer, answered by (user id), delivered.
   - `Event`: append-only per task (state change, error, usage numbers the runtime reports; never an estimate of its own).
   - Slots are a count, not a record: `max_active`, default 2.

### States
7. **A7.**
   ```
   queued -> claimed -> preparing -> running -> pr-open -> done
   running -> waiting-input | waiting-limit | paused -> resume-pending -> running
   pr-open -> resume-pending            (CI failed or a review asks for changes; at most two fix rounds)
   any not-final state -> failed | cancelled ;  failed -> queued   (a person presses retry)
   ```
   Only `preparing` and `running` hold a slot. `done` means **a person merged** the pull request. A pull request closed without a merge makes
   the task `cancelled`. Every transition is one store write together with its event.

### Scheduling
8. **A8. Deterministic.** A free slot is filled at the next tick. Candidates are `resume-pending` and `queued`. A task is skipped while a
   dependency is open or its scope overlaps a running or open task. Order: `resume-pending` first, then explicit priority, then
   `agent:vacation` (open decision A-3), then the oldest, then the lowest issue number. A task with no declared scope overlaps everything.
9. **A9. Budgets** (settings): check-in every 30 minutes, preferred 30 minutes, hard stop at 4 hours of active time. The check-in is not a
   timeout: a session whose files changed goes on; one that did not is asked once for a progress summary, paused and resumed later.

### Recovery
10. **A10.** After a restart the next tick loads the tasks, lists the VMs, looks for the Claude process and compares the git state in the VM
    with the store. A missing process with a valid session id is resumed (`--resume`). **A task never gets a second session id while the first
    can be resumed**; only a failed resume starts a new session with the handoff file, and that is an event. A VM with no task is stopped,
    reported and not deleted. Labels are set again from the store.
11. **A11. Nothing is claimed while a secret is `locked` or `missing`** (the vault is closed after a reboot) or the login has expired; the
    tasks keep their state and the page says why.

### Boundaries
12. **A12. Runtime trait:** `start(task, workspace, prompt) -> SessionRef`, `send`, `resume`, `stop`, `status`, `events(since)`, `metadata`;
    errors `limit(reset_at: Option)`, `auth`, `crashed`, `other`.
13. **A13. Forge trait:** `eligible_issues`, `claim`, `set_state_label`, `post_question`, `answers_since`, `push_bundle`, `open_pr`,
    `pr_state` (with CI). **It has no merge method, and there is no merge setting.**
14. **A14. The task prompt** holds only the issue number, URL, approved text, dependencies, branch, what to deliver and how to ask (ADR 0053).
    Repository rules come from CLAUDE.md and `.claude/rules/`; the prompt never repeats them. Later messages carry only what is new.
15. **A15. API:** the reads and changes are operations of ADR 0045 and appear on the contract of ADR 0039. No second API framework.
16. **A16. In 0.15.1:** one package `agents` in hobnix/official, off by default, `requires = ["incus"]`, three crates (orchestration, runtime,
    forge), one server, one runtime, one forge. More runtimes, forges, nodes and several accounts are only a boundary (#1546).

## Rejected options
- **A long-lived daemon.** Faster reaction, but a second supervisor with its own recovery; recovery after a restart is needed either way.
- **An SDK service.** It cannot manage VMs (ADR 0031); giving services host commands changes the permission model for every package.
- **One JSON file per task.** Readable, and no C code. But the claim and the "one live task per issue" rule need hand-written locking.
- **GitHub labels as the store.** Anyone with triage rights can change them, and a claim is not atomic.
- **A tick as an operation of ADR 0045.** One record per tick.
- **One SDK run per step** (the earlier plan): replaced by one resumable session per task (#1370).

## Security points for the owner's review
- **The tick runs as root** (it manages VMs) and parses untrusted input from GitHub and the VM in the same process that holds the GitHub
  credential. ADR 0014 confinement does not cover it. The alternative is a split (an unprivileged forge part, a small root part for Incus),
  which needs a host-command path the SDK does not have.
- Read access to the page and operations is `admin` only: task logs are untrusted text from a VM.

## Consequences
- The state is in one place, and a restart needs no special path.
- An answer or a freed slot waits up to one tick.
- Needs: #1125 (with its own record) before any task with a login; a musl C compiler for SQLite (#1389); #1374 first.
- Follows: #1375, #1377, #1378; `docs/PLAN-agents.md`.

## Open decisions (each with a recommendation)
- **A-1. Process model.** Recommended: the timer tick (A1).
- **A-2. Store.** Recommended: SQLite (A4).
- **A-3. What `agent:vacation` means.** No issue defines it. Recommended: an extra mark beside `agent:ready` for work the owner wants picked
  up first while away; it changes the order only and never loosens a rule.
- **A-4. The tick as unconfined root** in 0.15.1. Recommended: accept for 0.15.1 with all VM and GitHub parsing in safe Rust and size limits,
  and record the split as a follow-up.
- **A-5. No merge setting at all** (A13), where #1539 proposes "merge off". Recommended: none; automatic merge (#1546) would need a new
  record.

## Open points
- Whether `hs ext agents tick` from a unit records anything today: not checked.
- Whether the state file belongs in the backup of the server (it has no secret; without it open tasks are orphaned).
- Whether runtime and forge become packages of their own (#1517).

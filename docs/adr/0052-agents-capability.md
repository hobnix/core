# 0052: The agents capability: a deterministic orchestrator with one store, run by a timer

Status: Accepted (2026-12-25) by the owner, with every recommendation of this record. Amended (2026-12-27) by the owner: A17 to A22, one
view of all agents. Amended (2027-01-02) by the owner: A23, what a waiting task holds back. Nothing of the orchestrator is built.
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

This record and ADR 0053 to 0055 replace the earlier design, `docs/PLAN-autopilot.md` (removed; it is in the git history). It had a fresh run
per step, one job at a time, the label `agent:ok` and a later step that merged small changes automatically, which this record does not allow.
The build order is [PLAN-agents](../PLAN-agents.md).

## Decision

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
8. **A8. Deterministic.** A free slot is filled at the next tick. Candidates are `resume-pending` and `queued`. A queued task is skipped while a
   dependency is open or its scope overlaps a task that was taken and is not over (which overlaps count: A23). Order: `resume-pending` first, then explicit priority, then
   `agent:vacation` (decision A-3), then the oldest, then the lowest issue number. A task with no declared scope overlaps everything, except against a
   task that only waits (A23).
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

## Amendment (2026-12-27, accepted): what one view of all agents needs

Why: "one view of all agents" in [PLAN-agents](../PLAN-agents.md) wants to show every orchestrator, what each works on and what
needs a person. These rules add what the store (#1375) and the reads (A15) must carry for that. They add no interface and no permission.

17. **A17. Identity.** At its creation the store gets a random node id and a random orchestrator id and keeps them for its life. Neither is
    derived from the host name, a hardware id or the account. One store is one orchestrator on one node, so records do not repeat the ids;
    every read carries both.
18. **A18. Kind.** Every orchestrator a read reports has a kind, `managed` or `observed`. The orchestrator of this record is `managed`. Nothing
    in 0.15.1 produces `observed`: how a person's own session reports is a later record. A client offers no action on an `observed` one.
19. **A19. Current activity.** A `Session` has `activity` and `activity_at`. `activity` is one word of a closed set: `reading`, `editing`,
    `testing`, `working` (anything else), `waiting`; or `-` when unknown. It never holds a command line, a file name, a path or model text, so
    it cannot carry a secret or injected text to the page. It comes only from runtime events (A12) and is `-` when the session is not running.
20. **A20. Subagent.** A `Session` may name its active subagent (`subagent`, a name of at most 32 characters of `[a-z0-9-]`, else `-`).
    Subagents are not records.
21. **A21. Age.** Every read carries `as_of`, the end of the last completed tick. A client shows it, and shows no progress the store does not
    hold (no percentage).
22. **A22. Needs a person.** Derived when read, not stored: tasks in `waiting-input`, `pr-open` or `failed`, and an expired login or a secret
    that is `locked` or `missing` (A11).

Open with this amendment:
- Which runtime events give the words of A19 and the name of A20: not checked; it belongs to the checks of ADR 0053 R3. Until then `working`
  or `-`.

## Amendment (2027-01-02, accepted): a waiting task does not stop the queue
23. **A23.** Narrows the overlap rule of A8 for tasks that only wait. Without it, one open question or pull request of a task with no
    declared scope stops the whole queue. A task that works (`claimed`, `preparing`, `running`,
    `resume-pending`) holds back every queued task of its repository whose scope overlaps its own, and an unknown scope overlaps everything.
    A plain path is a file or folder (a trailing `/`, `/*` or `/**` is ignored), with no other pattern and no `..`; two overlap when they are
    equal or one is inside the other. The scope is unknown when it is empty or any entry is not a plain path.
    A task that waits (`waiting-input`, `waiting-limit`, `paused`, `pr-open`) holds back a queued task only where **both** declare plain
    paths and they overlap. The price: such tasks can change the same file, and a person resolves the merge conflict. The overlap rule decides only
    which queued task is taken: a resume is never held back by it.

## Rejected options
- **A long-lived daemon.** Faster reaction, but a second supervisor with its own recovery; recovery after a restart is needed either way.
- **An SDK service.** It cannot manage VMs (ADR 0031); giving services host commands changes the permission model for every package.
- **One JSON file per task.** Readable, and no C code. But the claim and the "one live task per issue" rule need hand-written locking.
- **GitHub labels as the store.** Anyone with triage rights can change them, and a claim is not atomic.
- **A tick as an operation of ADR 0045.** One record per tick.
- **One SDK run per step** (the earlier plan): replaced by one resumable session per task (#1370).

## Security points
- **The tick runs as root** (it manages VMs) and parses untrusted input from GitHub and the VM in the same process that holds the GitHub
  credential. ADR 0014 confinement does not cover it. The alternative is a split (an unprivileged forge part, a small root part for Incus),
  which needs a host-command path the SDK does not have.
- Read access to the page and operations is `admin` only: task logs are untrusted text from a VM.

## Consequences
- The state is in one place, and a restart needs no special path.
- An answer or a freed slot waits up to one tick.
- Needs: #1125 (with its own record) before any task with a login; a musl C compiler for SQLite (#1389); #1374 first.
- Follows: #1375, #1377, #1378; [PLAN-agents](../PLAN-agents.md).

## Decided by the owner (2026-12-25)
- **A-1. Process model:** the timer tick (A1).
- **A-2. Store:** SQLite (A4).
- **A-3. `agent:vacation`:** an extra mark beside `agent:ready` for work the owner wants picked up first while away. It changes the order
  only and never loosens a rule.
- **A-4. The tick runs as unconfined root** in 0.15.1, with all VM and GitHub parsing in safe Rust and size limits. Splitting it is a
  follow-up.
- **A-5. There is no merge setting** (A13). Automatic merge (#1546) would need a new record.

## Open points
- Whether `hs ext agents tick` from a unit records anything today: not checked.
- Whether the state file belongs in the backup of the server (it has no secret; without it open tasks are orphaned).
- Whether runtime and forge become packages of their own (#1517).

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- Is the state file part of the server backup? **Decided:** Yes. It holds no secret, and without it open tasks are orphaned.
- Do runtime and forge become packages of their own? **Decided:** Not until a second runtime or forge exists.

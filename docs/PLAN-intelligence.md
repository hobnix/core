# Plan: Hobnix Intelligence, agents that help operate a node (2026-12-25)

Status: **proposed**, not decided by the owner; nothing built, nothing run. Epic hobnix/core#1881 (milestone "Later — after 1.0"). Not part of 0.15
(ADR 0035 item 4). Not tested on hardware yet.

Source: an architecture handover written outside the repository ("Hobnix Intelligence"). This plan keeps what fits the code and the accepted
records, says where it does not, and orders the rest.

## The goal: one Intelligence with sectors

The owner, 2026-12-29: Hobnix Intelligence should become a full system with sectors: a guard for security and other problems on the node,
development, and so on. This section and the three after it propose how. They are **proposed**: the direction is the owner's, the
design is not decided.

A sector is a role on one system, not a system of its own (I1, I5). All sectors share the overview, the records, the approvals and the
journal. A sector differs in what it watches, what it may read, what it may propose and where its results may go.

| Sector | Watches | May do after a person's yes | Results may go to | Needs a model |
| --- | --- | --- | --- | --- |
| **Guard** | sign-ins, account and permission changes, exposed services (#1883) | run a named operation, for example lock an account or close a route | the node and the owner only | no to detect, yes to explain |
| **Caretaker** | failed jobs, disks, pools, backups, updates, health (ADR 0044) | run a named operation, for example start a scrub or retry a backup | the node; a code bug becomes a draft issue | no to detect, yes to explain |
| **Development** | issues a listed person marked (Hobnix Agents, ADR 0052 to 0055) | open a pull request; a person merges | GitHub | yes |
| **Desk** (later) | the other three, and questions of the person | nothing by itself: it sends work to a sector | the person | yes |

Each sector can be turned on alone. A node with every sector off works as today.

## The workshop: how a person sees it

Intelligence is the whole; Hobnix Agents is the engine of one department. It is shown as a workshop with departments, drawn like an idle
game **for easier understanding, not as a game**: the person is the manager, with no points, levels, rewards or progression (the owner,
2026-12-29).

| Department | Sector | Workers |
| --- | --- | --- |
| Front desk | Desk | receptionist: the inbox, and who the person talks to |
| Security | Guard | guards |
| Operations | Caretaker | caretakers |
| Engineering | Development | developers (Hobnix Agents) |
| Quality | proof and test lab (new) | testers: run tests, check that a fix works |

Three kinds of worker: **watchers** are always on and use no model; **specialists** use a model and are called when a case needs thought;
**hands** make the change (a named operation, or a coding session).

What the manager does:

- **Decides** what waits in the inbox.
- **Hires and lets go:** turns a role on or off, or adds a parallel worker. The real cost is shown (memory, processor, usage limit).
- **Grants permissions**, one kind of action at a time, and takes them back.

Each worker has a random name and look, which the person can change, and always shows its job title. With several servers, each is a building
(Hobnix Cloud, later).

A clickable mockup with sample data exists, private to the owner.

## The idea at the centre: cases that close

Sectors alone give four tools side by side. What makes it one intelligence is that they work on the same **case** and follow it to the end:

**notice → understand → decide → fix → prove**

- **Notice** needs no model: a check, a job or an event opens the case.
- **Understand:** a model collects what belongs to it (the last update, the disk's history, an earlier case) and says what it thinks happened
  and how sure it is.
- **Decide:** the person, in one inbox, with a plan or the exact issue text.
- **Fix:** an operation on the node, or a pull request by Development.
- **Prove:** the sector that noticed it looks again, after the job ran or the release with the fix was installed. A case is **done only when
  the problem is seen to be gone**; otherwise it opens again with what was tried. This is what no chat assistant or issue tracker does: they
  end at "fixed", not at "it works here".

Two things grow out of closed cases:

- **Memory.** A proven case is kept on the node as a playbook: this sign, this fix. The next time it is proposed at once, without a model.
- **Permission, one kind of action at a time.** Every action starts at "ask". The person sees how often it was approved and proven, and may
  allow that one action on its own (for example: retry a failed backup once). Never for destructive actions, security changes or merges, and
  a failed proof puts it back to "ask". This needs the record of its own that I8 asks for.

People see one Intelligence with one inbox, not a set of bots. The sectors are who works on a case.

## Findings: how the sectors work together

Sectors do not talk to each other in free text. A case starts as a **finding**, a record that a person can read:

| Field | Content |
| --- | --- |
| sector, source | who saw it, and the job, event or check it came from |
| severity, first and last seen, count | the same problem again raises the count, it does not add a finding |
| evidence | the lines and values it rests on, size-limited, kept on the node |
| explanation, proposal | optional, written by a model and marked as such |
| state | new, dismissed, accepted, fixing, waiting for proof, done |

An accepted finding takes one of three routes:

1. **A problem on this node** (a full pool, a wrong setting): a proposed operation, shown as a plan; the person confirms it, and it runs as a
   job. The rules for destructive commands apply unchanged.
2. **A fault in Hobnix or a package** (code): a draft issue. The person reads the exact text and creates it. Development takes it only after
   the person also sets `agent:ready` (ADR 0054). Two separate steps, on purpose.
3. **A security finding:** it stays on the node and in the owner's notifications. **It never becomes a public issue.** If it is a weakness in
   Hobnix itself, the person reports it privately.

The development sector cannot reach the node (ADR 0055 V6). It repairs code, not the server.

## First slice: report a failed job as a bug, without AI

On a failed job, a button **Report as bug** (and a command for it):

1. The node builds a draft: what was run, the step that failed, the last log lines, the versions of core and packages.
2. Fixed rules remove known secret values (as the process runner of `hobnix-core` does for its output), long tokens, addresses, host names,
   user names and share names. Rules miss things, so the person reads and can edit the whole text before it leaves the node.
3. The person creates the issue: the first version opens GitHub's new-issue page with the text filled in, so the node needs no GitHub
   credential. A long text is copied instead.
4. Nothing is labelled for agents. That stays a step of its own.

This is useful alone, gives the finding record its first user, and can be built before any model is involved.

## Principles kept from the handover

- A node works fully without AI and without Hobnix Cloud.
- Detecting a security event does not need a model. A model explains and suggests.
- Agents use named operations with a role, never an open shell, and every action is journalled.
- An agent cannot raise its own permissions. A request from Cloud or a peer is checked by the node that runs it.
- Core and Cloud do not depend on each other.

## What exists

| Handover | In the repository |
| --- | --- |
| Tool registry, permissions, validation, audit | The operations of `hobnix-core` (`ops::all()`, ADR 0036), `Requester`, roles (ADR 0012), jobs (ADR 0038), `docs/api/openapi.json` |
| Event infrastructure | ADR 0005, job events (ADR 0040, Proposed), `history.db` (ADR 0042, 0043), health and notifications (ADR 0044, not built) |
| Coding agents | Hobnix Agents, milestone 0.15.1 (#1370), later #1546. Design: ADR 0052 to 0055, plan `docs/PLAN-agents.md` |
| Cloud | Epic #1516: optional, separate service, after 1.0. Nothing built |
| Tokio runtime | `hobnix-daemon` uses it. `hobnix-core` is blocking and a test refuses Tokio there |
| Sign-in and account event detection | Not found as a feature. New work (#1883) |

## Where the handover differs, and the proposal

| # | Handover | Proposed |
| --- | --- | --- |
| I1 | `intelligence-coding` with its own runtime, sandbox and orchestrator | **One system: Hobnix Agents.** It already decides one VM per task, no GitHub token in the VM, no automatic merge, the owner's own Claude account. Intelligence does not add a second one. Other runtimes and forges are #1546 |
| I2 | A new repository `hobnix/intelligence` with seven crates | **No new repository now.** There is no second consumer (Cloud does not exist). The node package lives in `hobnix/official`, on the SDK crates. Split shared crates out when Cloud needs one |
| I3 | A capability under `core/capabilities/` | A package in `hobnix/official`, as Hobnix Agents |
| I4 | A tool registry of its own | The operations of the core are the tools. A new requester kind for agents; no parallel permission model |
| I5 | Orchestrator, agent-to-agent messages, many agent kinds | Sectors are roles on one system and share findings, not messages. Start with **one** read-only assistant; a further part only when a task needs it |
| I6 | Cloud as microservices | Not recorded in this repository; #1516 says a separate service with its own API. Its internal shape belongs to the Cloud records (#1520, #1521) |
| I7 | Community agents | Not planned. Would follow package signing and trust if ever |
| I8 | Autonomous remediation | Observe, then approve each change. Autonomous rules only after a record of their own |

## Risks the handover does not name

- **Prompt injection.** Log lines, user names, file names and data from a peer can be written by an attacker. They are untrusted input and must never
  be able to start a change.
- **Data leaving the node.** A local agent with a hosted model sends logs and configuration out. The owner sees what is sent and turns it on;
  secrets are never sent.
- **Model accounts.** Hobnix Agents uses the owner's own login. Which key or account an assistant may use is a question of its record.
- **Size.** A local model needs memory and possibly a GPU that a home server may not have. Every step must be useful without one.

## Risks of sectors

- A finding's evidence is text an attacker may have written. It is shown as data; it never starts an operation, an issue or an agent task.
- A development task that fails must not report itself as a new bug and be picked up again: findings from agent work are never drafted as
  issues automatically.
- Many alerts teach a person to ignore them: one finding per problem, a limit per day, and a dismissed one stays dismissed until it changes.
- Model use costs the owner's usage limit or money: each sector shows what it used and has its own limit.

## Order

| Step | What | Needs |
| --- | --- | --- |
| 1 | Development sector: Hobnix Agents, 0.15.1 (#1370) | under way |
| 2 | Report a failed job as a bug (first slice above) | job records (ADR 0038) |
| 3 | Records: agents on core operations (#1882), and the finding record | 0.15 operations |
| 4 | Guard and Caretaker detection without AI (#1883, ADR 0044), writing findings | step 3 |
| 5 | Explanations by a read-only assistant | step 4; a record on which model and account |
| 6 | Changes with approval | step 5 on hardware |
| 7 | Desk, fleet context and analysis in Cloud | #1516, peer trust ([PLAN-peer-network](PLAN-peer-network.md)) |

Implementation issues for steps 2 to 7 are written after the records are accepted.

## Open questions for the owner

1. Milestone: after 1.0 (proposed, as Cloud), or earlier? Steps 2 and 4 are useful without a model and could move earlier by themselves.
2. Is a Cloud built as microservices decided? If so, it needs a record under #1516.
3. Are Guard and Caretaker two sectors (proposed: their results may go to different places), or one?
4. Is step 2 wanted soon after 0.15.1?
5. Which names are shown to people: Guard, Caretaker, Development, Desk, Quality are working names.
6. Cases that close, playbooks and permission per action: is this the shape wanted?
7. Is Quality a department of its own (proposed), and are "when this happens, do that" rules without a model (a watcher and a hand) wanted as
   part of Operations?

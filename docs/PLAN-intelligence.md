# Plan: Hobnix Intelligence, agents that help operate a node (2026-12-25)

Status: **proposed**, not decided by the owner; nothing built, nothing run. Epic hobnix/core#1881 (milestone "Later — after 1.0"). Not part of 0.15
(ADR 0035 item 4). Not tested on hardware yet.

Source: an architecture handover written outside the repository ("Hobnix Intelligence"). This plan keeps what fits the code and the accepted
records, says where it does not, and orders the rest.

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
| Coding agents | Hobnix Agents, milestone 0.15.1 (#1370), later #1546. Design: `docs/PLAN-autopilot.md` and the changes recorded in #1370 |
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
| I5 | Orchestrator, agent-to-agent messages, many agent kinds | Start with **one** read-only assistant that also does diagnosis. Analyst, Sentinel and orchestration become separate parts only when a task needs them |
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

## Order

| Step | What | Needs |
| --- | --- | --- |
| 1 | Records: agents on core operations (#1882) | 0.15 operations |
| 2 | Security events without AI (#1883) | ADR 0044 built |
| 3 | Read-only local assistant | step 1 |
| 4 | Changes with approval | step 3 on hardware |
| 5 | Fleet context and analysis in Cloud | #1516, peer trust ([PLAN-peer-network](PLAN-peer-network.md)) |

Implementation issues for steps 3 to 5 are written after the records are accepted.

## Open questions for the owner

1. Milestone: after 1.0 (proposed, as Cloud), or earlier? Step 2 is useful alone and could move earlier by itself.
2. Is a Cloud built as microservices decided? If so, it needs a record under #1516.

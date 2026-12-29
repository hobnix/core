# Plan: Hobnix Agents, milestone 0.15.1

Contributor document, not a guide. Written 2026-12-25. Epic #1370. Parts are built ([Where it stands](#where-it-stands-2026-12-29)); nothing
of it has run on a server. It replaces `PLAN-autopilot.md`.

A person labels a GitHub issue; a Claude Code session implements it in its own VM, asks questions as issue comments, and opens a pull
request, while another task goes on. **A person merges, releases and tests on hardware.**

The design is in five accepted records. This plan does not repeat them:

| Record | Holds |
| --- | --- |
| ADR 0052 (`docs/adr/`) | the orchestrator: tick, store, states, scheduling, recovery, interfaces |
| ADR 0053 (`docs/adr/`) | Claude Code: sign-in, settings, sessions, events, limits, checks before build |
| ADR 0054 (`docs/adr/`) | GitHub App, labels, questions and answers, pull requests, polling |
| ADR 0055 (`docs/adr/`) | task VM, proxy, bundles, held paths, CI secrets |
| ADR 0057 (`docs/adr/`) | package secrets (#1125), for the App key of ADR 0054 |

## Where it stands (2026-12-29)
Built and merged in hobnix/official, tested against stand-ins only. **It takes up no issue yet. Not tested on hardware.**

| Part | State |
| --- | --- |
| Store, states, recovery, scheduling, budgets, limits, fix rounds (#1375, most of #1377) | built |
| GitHub App adapter (#1543) | built, against a fake GitHub |
| Task VMs: sessions, bundles (#1376) | built, against a stand-in for Incus |
| Network, rules, proxy (ADR 0055 V6 to V8) | built; never run against Incus |
| Commands `settings`, `set`, `setup`, `tick`; page with tasks and workers; a first guide (#1378) | built |

Missing before the first watched task:

| What | Needs |
| --- | --- |
| The task VM image and the sign-in VM | the owner's choice of what the image holds besides Claude Code and git; then the checks of ADR 0053 R3 on a server |
| The App key as a package secret | core API 12 in the core that `index.yml` of hobnix/official pins (it also runs the signing job, so the owner reviews the pin) |
| Memory and disk check before a task (ADR 0055 V3) | the size of the reserve |
| The timer, page buttons and settings fields, events checked on a server | the above |

## Where the issues say something else
The records are newer and count.

- #1540 and #1376: the Claude login is not a package secret copied into the VM; the person signs in in Claude Code itself (ADR 0053 R1, R2).
- #1543: a GitHub App, not a fine-grained token of the owner (ADR 0054 G1).
- #1539: there is no merge setting (ADR 0052 A13).

## Before the build
| What | Who | State |
| --- | --- | --- |
| Move #1125 to milestone 0.15.1 (ADR 0057 P-1) | owner or board | decided 2026-12-25; the issue still says 0.15 |
| CI: no secret where pull request code runs (ADR 0055 V13) | pull request | approved 2026-12-25 |
| CI settings: protection of the environment `release`, read-only default token, "Actions may approve pull requests" off; put `CACHIX_AUTH_TOKEN` in an environment limited to `develop` and tags | owner | not checked |
| A 0.15 core tag with the SDK to pin | release | `v0.15.0-beta.2`, used by the packaging trial |
| The C compiler of package builds (#1389): SQLite and TLS need one | build | decided 2026-12-27: nixpkgs `pkgsCross.musl64.stdenv.cc` pinned in the package repository, `rust-lld`, a run check ([extensions-sdk.md](extensions-sdk.md) "How a shipped program is built"); hobnix/official#51, merged 2026-12-27 |
| Create the GitHub App, install it on the repository, note its ids | owner | open; needed for step 6 |
| Branch rules so only a person merges (ADR 0054 G-3), checked against the owner's own pull requests | owner | open; needed before step 9 |
| A server with Incus and room for two VMs of 4 vCPU and 8 GiB | owner | not measured |

## Build order
On 2026-12-27 the owner decided that 0.15.1 is built beside 0.15 (ADR 0035, amendment of that day). The
steps run in the order of their needs and do not wait for 0.15.0. The SDK is pinned to `v0.15.0-beta.2` until a newer tag is needed.

Each step is done when it is merged; a run on a server is a box in the hardware-test tracker. The package is `agents` in hobnix/official.

| # | Issue | Content | Still needs |
| --- | --- | --- | --- |
| 1 | #1125 | package secrets as ADR 0057 | nothing |
| 2 | #1544 | hobnix/core: task issue template and labels | nothing |
| 3 | #1374 | packaging trial on the 0.15 SDK, renamed to `agents` (draft hobnix/official#46) | core tag |
| 4 | #1375 | store, states, recovery, tick (ADR 0052) | 3 |
| 5 | #1376, first part | the checks of ADR 0053 R3 in a throwaway VM; results written into the record | a server, the owner's sign-in |
| 6 | #1543 | GitHub App adapter, tested against a fake GitHub (ADR 0054) | 1, 4, the App |
| 7 | #1376, rest | VM image, bridge, proxy instance, bundles, sessions; about 10 watched tasks (ADR 0053, 0055) | 4, 5, the CI change |
| 8 | #1377 | two slots, order, budgets, limits, fix rounds | 6, 7 |
| 9 | #1378 | page, operations, settings, guide, release | 8; operations of packages (ADR 0045, #1126) |
| 10 | #1545 | acceptance on the owner's server, 48 hours | 2, 9, branch rules, CI settings, lab run of the network rules |

Steps 1, 2, 3 and 5 can start side by side. Step 5 comes before the runtime code, because a failed check sends ADR 0053 back to the owner.

The bridge, its ACL and the proxy instance (ADR 0055 V6 to V8) have no issue of their own; they are part of step 7 unless they get one. A lab
run tries, from inside a task VM, every destination that V6 says is closed.

## One view of all agents, and the workshop (2026-12-27)

Status: the order and the way own sessions report were decided by the owner on 2026-12-27; the data model is A17 to A22 of ADR 0052. An
ingest interface needs its own record first. Nothing is built or run. Not tested on hardware yet.

### Aim
One look shows every orchestrator, what each is working on and what needs the person. The page of #1378 lists the tasks of one server's
orchestrator; the person's own Claude Code sessions (on a PC or in the cloud) orchestrate agents too and would not appear.

### Model
`node -> orchestrator -> task (issue) -> session -> subagents`, with two kinds of orchestrator:

| Kind | What | The view can |
| --- | --- | --- |
| managed | the `agents` package on a server | show, pause, resume, cancel, retry, show and link its questions |
| observed | a Claude Code session of the person's own, which reports what it does | show only |

What the store and the reads need for this is the amendment A17 to A22 of ADR 0052 (accepted 2026-12-27), which #1375 builds. The existing `Event` record stays the source for history.

### The overview
In this order: what needs the person (questions, pull requests to merge, failures), what works now (who, which issue, where, since when),
then counts of queued, waiting for the usage limit and finished. The tick runs every 2 minutes (A1), so the view says how old its data is.

### The workshop, a second view of the same data
Drawn like an idle game, for easier understanding. **It is not a game** (the owner, 2026-12-29): the person is the manager, and there are no
points, levels, rewards or progression. Orchestrators run a workshop, sessions are workers, subagents are helpers, the task slots of A7 are
the work slots, a question is a raised hand, and a "while you were away" list sums up what happened. Departments and what a person can do
there are in [PLAN-intelligence](PLAN-intelligence.md).

- Every worker and step comes from a record. No invented progress, no invented activity for an idle worker, and no percentage that the
  runtime does not report.
- A worker gets a random name and look when it is added, kept until the person changes it. The job title is always shown beside the name.
- The plain list stays, with a switch between the two. The workshop has its own art.
- A security alert looks plain and serious in both views, never like a game event.

### Guards, later
Security workers on the same model: detection without a model (#1883), an explanation and a proposal from Hobnix Intelligence
([PLAN-intelligence](PLAN-intelligence.md)), and a change only after the person approves it.

### Order
| When | What |
| --- | --- |
| with #1375 | A17 to A22 of ADR 0052 |
| 0.15.1, with #1378 | the overview, managed orchestrators only |
| after #1545 | observed sessions and the workshop view (#1546) |
| after security events exist (#1883) | guards |
| after 1.0 | a fleet view in Hobnix Cloud (#1516): each node sends summaries outward, without logs or credentials; an action from Cloud is a request that the node checks itself |

### Decided (2026-12-27)
1. The order above is right: the workshop waits until the plain overview has run.
2. A person's own sessions show through their GitHub branches and pull requests first. A new authenticated interface only if that is too
   little, with its own record; a cloud session should not reach a home server.

Open: which events of Claude Code can feed a view of sessions and subagents (not checked).

## Follow-ups without an issue
- Split the tick into an unprivileged part and a small root part (ADR 0052 A-4).
- Ask Anthropic whether the sign-in of ADR 0053 is allowed, before the package is published for other people.
- Later features are #1546.

## Acceptance
The criteria are in #1370 and #1545. Criterion 1 names a draft pull request; ADR 0054 G10 as amended opens a draft and marks it ready at once.

# Plan: Hobnix Agents, milestone 0.15.1

Contributor document, not a guide. Written 2026-12-25. Epic #1370. Nothing of the feature is built or run on a server. It replaces
`PLAN-autopilot.md`.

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
| A 0.15 core tag with the SDK to pin | release | open |
| The C compiler of package builds (#1389): SQLite and TLS need one | build | decided 2026-12-27: nixpkgs `pkgsCross.musl64.stdenv.cc` pinned in the package repository, `rust-lld`, a run check ([extensions-sdk.md](extensions-sdk.md) "How a shipped program is built"); hobnix/official#51, not merged |
| Create the GitHub App, install it on the repository, note its ids | owner | open; needed for step 6 |
| Branch rules so only a person merges (ADR 0054 G-3), checked against the owner's own pull requests | owner | open; needed before step 9 |
| A server with Incus and room for two VMs of 4 vCPU and 8 GiB | owner | not measured |

## Build order
Each step is done when it is merged; a run on a server is a box in the hardware-test tracker. The package is `agents` in hobnix/official.

| # | Issue | Content | Still needs |
| --- | --- | --- | --- |
| 1 | #1125 | package secrets as ADR 0057 | nothing |
| 2 | #1544 | hobnix/core: task issue template and labels | nothing |
| 3 | #1374 | packaging trial on the 0.15 SDK, renamed to `agents` (draft hobnix/official#46) | core tag, hobnix/official#51 |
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

## Follow-ups without an issue
- Split the tick into an unprivileged part and a small root part (ADR 0052 A-4).
- Ask Anthropic whether the sign-in of ADR 0053 is allowed, before the package is published for other people.
- Later features are #1546.

## Acceptance
The criteria are in #1370 and #1545. Criterion 1 names a draft pull request; ADR 0054 G10 as amended opens a draft and marks it ready at once.

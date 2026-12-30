# 0035: 0.15 is the Rust release, and rules have no exceptions

Status: Accepted (2026-11-28) by the owner. All items are decided; items 10 to 15 were confirmed after the first nine, the same day. Amended (2026-12-04): the owner's decision on
the scope of the DCO check is in "Amendment" below; it narrows item 7. Amended (2026-12-27): what item 13 does not wait for is in "Amendment
(owner decision of 2026-12-27)" below. Amended (2026-12-27): Hobnix Agents is built beside 0.15, in
"Amendment (owner decision of 2026-12-27): Hobnix Agents is built beside 0.15". Amended (2026-12-28): what stays
in `web-serve.py` past 0.15.0 is in "Amendment (owner decision of 2026-12-28)". Amended (2026-12-29): removing the old code and step P8 move to
0.16, in "Amendment (owner decision of 2026-12-29)".
Issue: hobnix/core#1189 (epic: Rust as the main language). Related: ADR 0001, 0032, 0033, 0034, docs/PLAN-core-daemon.md, docs/PLAN-rust.md,
docs/PLAN-game-servers.md, docs/CODE-PRACTICES.md.

## Context

What is true today, checked on `develop` on 2026-11-28 (paths relative to the repository):

- **Moving for its own sake is not allowed.** ADR 0001 "When a command moves to Rust" lets a command group move only when it "is being changed
  anyway for a feature or a fix" ("No move for the move's sake, except the pilot") **and** at least one "good reason" holds.
- **0.15 is smaller than the whole move.** ADR 0033 D13 and docs/PLAN-core-daemon.md section 15.2 put steps P0 to P4 into 0.15; P5 (Rust CLI) to P8
  (remove `sys`, `web-serve.py` and Python) come later.
- **Old code stays for one release** beside the new code (ADR 0001 "Done means"), so a release can never be the one that removes what it ports.
- **New features beside the move** are already ruled out: docs/PLAN-core-daemon.md section 13 lists "new product features added while old ones
  move" under "Not in this plan". The game server work (hobnix/core#1409) and the autopilot (#1370) were added to milestone 0.15 in spite of it.
- **The rules have exceptions.** Baselines let files off a check (`tests/shellcheck-ratchet.tsv`, `tests/rust-size-ratchet.tsv`,
  `tests/pool-names-ratchet.tsv`, `tests/web-ratchet.tsv`), `.leak-allow` and lists inside tests let findings off, code carries per-line and
  per-file suppressions, docs/PLAN-rust.md records three Python programs as debt, and `HS_ALLOW_PRIMARY=1` overrides a guard. Three process rules
  let a gate be skipped: the label `agent-pr` skips the DCO check, a new security advisory only reports on a pull request, and a test-lab run
  ticks `[lab]` boxes of a hardware-test tracker.
- **One server.** The owner is the only one who runs Hobnix, and accepts that 0.15 takes long.

## Decision

### Decided

0.15:

1. **0.15 moves the code to Rust,** as much of it as ADR 0032 decision 3 and ADR 0033 D12 do not keep in bash. A command group moves because
   0.15 is the Rust release: neither the "touch it, move it" condition nor a "good reason" of ADR 0001 is needed. This replaces both in ADR 0001,
   the touch rule in docs/PLAN-rust.md and "when it is next changed" in docs/CODE-PRACTICES.md "Shell". The other conditions of ADR 0001 stay:
   characterization tests first, the output in the OpenAPI document, errors mapped to the exit codes.
2. **0.15 holds steps P0 to P8** of docs/PLAN-core-daemon.md, with `hobnix-web` (P6) and the improvements of the Rust SDK. This replaces ADR 0033
   D13. The order of the steps stays, storage last.
3. **A 0.15 beta that has run on the owner's server is the side-by-side release.** Old and new code ship together in that beta with the way back.
   After it has run there, the old code is removed before 0.15.0. This replaces "one release" in ADR 0001 "Done means", ADR 0032 decision 4,
   docs/PLAN-core-daemon.md section 15 and the migration map, for the moves made in 0.15.
4. **No new product features in 0.15** while old ones move (section 13 of the plan stays as written). The feature work of the game servers and of
   the autopilot moves to a later milestone. Design records, the prototype (#1410) and the backup fix (#1408) stay, so that the new core leaves
   room for the features. The fix of #1408 is written in Rust, with the port of the backup command.

Rules without exceptions:

5. **No rule has exceptions.** No list of files, findings or lines that a rule does not apply to, no tolerated baseline, no suppression of one
   finding, no debt entry and no manual override. Where code cannot follow a rule as written (a command line program has to print), **the rule's
   text says where it applies,** for a whole kind of code, and the tool is configured to match. When work collides with a rule, the rule, the
   order or the scope is changed by a decision, for everyone.
6. **The existing exceptions are removed.**
7. **The label `agent-pr` no longer skips the DCO check.** An AI tool still never adds a sign-off; a person signs off the commits of an AI
   session. This replaces the skip in CLAUDE.md "Git", CONTRIBUTING.md, `.github/workflows/dco.yml` and `scripts/dev/dco-check.sh`.
8. **A new security advisory fails a pull request** as it fails a push. This replaces `continue-on-error` of the advisory step in
   `.github/workflows/ci.yml` and the sentence in docs/CODE-PRACTICES.md "Dependencies".
9. **Only a run that a person saw ticks a box** of a hardware-test tracker. This removes the test-lab exception of CLAUDE.md "Board"
   (`tick --box <k> --lab ...`).

Items 7 to 9 apply when the change that builds them is merged; until then CI and the tools behave as before.

What the items above mean:

10. **What "has run on the owner's server" means** (item 3): each moved command group has a step in the hardware-test tracker of 0.15 that names
    the beta, and the old code is removed only when that box is ticked. Such a box does not move on to the next release: the rule in CLAUDE.md
    "Board" says so. So 0.15.0 is released only when every one of these boxes is ticked.
11. **What counts as a new product feature** (item 4): something a person can do with Hobnix that they could not do with 0.14. Ports, fixes,
    work on the core, the daemon, the job system, `hobnix-web` and the Rust SDK that the move needs, and design records are not.
12. **The announcement of step P8** ("announced one release earlier") is made in the release notes of the beta.
13. **All existing exceptions are gone before 0.15.0** is released.
14. **Until an existing exception is gone** it may only shrink, and nothing is added to it.
15. **The feature work of item 4 is in the milestone 0.16 "Game servers and autopilot".** Translations, Virtualization and Networking move up by
    one, to 0.17, 0.18 and 0.19. The work "test-lab ticks the lab boxes" (#1372) is dropped (item 9).

## What changes in older records on acceptance

The text of these records is not edited. Each has a Status note that points here.

| Record | Change |
|---|---|
| 0001 Rust behind the `hs sys` contract | "When a command moves to Rust": the "touch it" condition and the "good reason" requirement do not apply in 0.15 (item 1). "Done means": for moves made in 0.15 the beta is the one release (item 3). Both lists "Stays" stand, except that human commands move with the Rust CLI (ADR 0033 D4, step P5). |
| 0032 Rust is the main language | Decision 4: the same change of "one release side by side" (item 3). The rest stays. |
| 0033 One Rust core, one daemon | D13 is replaced: 0.15 holds P0 to P8 (item 2). In the table "What changes in older records", "one release side by side" reads with item 3. |

## Consequences

- Easier: one decision on what 0.15 is; no port waits for a feature; a rule that passes means what it says.
- Harder: 0.15 is much larger than "Core and Jobs" was, with no release in between that removes old code before 0.15.0; game servers and the
  autopilot come later; the backup fix waits for the port of the backup command, and storage and backup are last in the order; a person has to
  sign off every commit of an AI session and see every lab run; a new advisory can block an unrelated pull request until it is solved.
- Until #1408 is built, a volume attached with `hs ct <name> storage add <pool>` is not in the backup. The owner's server had no such volume on
  2026-11-28.
- Follow-up: file the issues per area from the migration map; remove the exceptions; build items 7 to 9; move the feature issues out of 0.15.

## Open points

1. Python for extensions once Python leaves the server image (ADR 0033 open point 4, hobnix/core#1383). Step P8 needs it.
2. The web server record (hobnix/core#1266) is needed before the first route of `web-serve.py` is replaced.
3. Which shell stays: ADR 0033 D12 names the kinds; no count of the lines exists.
4. Nothing here is built. Not tested on hardware yet.

## Amendment (owner decision of 2026-12-04, after acceptance): the scope of the DCO check

The owner made this decision after this record was merged. Item 7 keeps its text; this amendment narrows it.

- **The DCO applies to commits by people.** From 2026-12-04, while the owner is the only contributor, a pull request from an AI session
  carries the label `agent-pr`, has no sign-off, and the DCO check does not run on it (`.github/workflows/dco.yml`). An AI tool still never
  adds a sign-off. This is the scope of the rule, written where it applies (CLAUDE.md "Git", CONTRIBUTING.md "Sign your commits (DCO)"),
  not an exception.
- **Review:** the scope is reviewed before outside contributions open (planned around 0.17).
- **What stays of item 7:** only `dependabot[bot]` and `github-actions[bot]` are exempt as bots, by exact name and email
  (`scripts/dev/dco-check.sh`), and the sign-off steps for people in CONTRIBUTING.md.

## Amendment (owner decision of 2026-12-27, after acceptance): what item 13 does not wait for

The owner made this decision on 2026-12-27 (#1450). Item 13 keeps its text; this amendment narrows it. Item 14 still applies to all three.

- **The four Python programs** added after ADR 0032 that are not ported yet (`ext_state.py`, `pkg_blueprint.py`, `schema_options.py`,
  `ext_watch.py`) may slip past 0.15.0 if the step that moves their callers slips (docs/PLAN-rust.md).
- **The tolerated list of the pool names check** (`tests/pool-names-ratchet.tsv`) waits for hobnix/core#459.
- **The collector's own database access** does not keep #1450 open.

## Amendment (owner decision of 2026-12-27): Hobnix Agents is built beside 0.15

The owner decided: "lets work on 0.15.1 in 0.15 as well". Items 4 and 15 keep their text; this amendment says where item 4 applies.

- **The work of the milestone "0.15.1 — Hobnix Agents" may be built while 0.15 is open.** It is a package in hobnix/official (ADR 0052 to 0055,
  [PLAN-agents](../PLAN-agents.md)), and what hobnix/core needs for it is part of the same milestone.
- **Item 4 stays for everything else**: no other new product feature in 0.15 (game servers, the storage model, networking, peers).
- **What does not change:** 0.15.1 work is no reason to hold back or widen 0.15.0; it goes into `develop` in small pull requests, with no
  long-lived feature branch; every other rule of this record stays.

## Amendment (owner decision of 2026-12-28, after acceptance): what stays in `web-serve.py` past 0.15.0

Items 2 and 3 keep their text; this amendment says where they do not apply.

- **Requests with an API token** stay in `web-serve.py` (ADR 0037 rule 6). The handlers they use, with their `READS` and `CHANGES` entries and
  their `hs sys` handling, may be removed in 0.16. The rest of those route groups stays under item 3.
- **The VM console** (`/api/vmconsole`, `/api/vmconsole/ws`) moves to `hobnix-web` after 0.15, in #1966: ADR 0037 rule 6 keeps it in
  `web-serve.py` until the viewer of ADR 0021 exists.

## Amendment (owner decision of 2026-12-29, after acceptance): the old code is removed in 0.16

The owner accepted the change that [PLAN-next-milestones](../PLAN-next-milestones.md) proposed. Items 2, 3, 10 and 15 keep their text; this
amendment says what replaces them.

- **Item 2 (scope):** 0.15 holds the parts of P0 to P7 that are in its milestone. What is left of P7, step P8 and the removal of ported old code
  are 0.16.
- **Item 3 (side by side):** old and new code ship together in the 0.15 beta and in 0.15.0, with the way back. The old code is removed in 0.16,
  not before 0.15.0.
- **Item 10 (the boxes):** the boxes of the 0.15 tracker that name a beta still guard the removal. A group's old code is removed only when its box
  is ticked, and such a box does not move on to the next release. They no longer hold back 0.15.0.
- **The hardware gate of 0.15.0:** it is released after the owner has run a beta on the server and the way back was seen to work for the groups
  that are on by default. Item 9 applies: only a run that a person saw counts.
- **Item 15:** 0.16 also holds the finished move: what is left of P7, P8 and the removals.
- **What does not change:** items 4 to 9 and 11 to 14, with the earlier amendments. Item 12 (P8 is announced in the notes of the beta) stands.

The cost is that two implementations live for one more release. Nothing here is built. Not tested on hardware yet.

## Amendment (owner decision of 2026-12-30, after acceptance): 0.16 is built beside 0.15.0

Items 4 and 15 keep their text; this amendment says where 0.16 work goes while 0.15 is tested.

- **0.16 is built on the milestone branch `0.16`** (docs/RELEASE-PROCESS.md). Its pull requests target that branch; `develop` is merged into it
  and holds only what 0.15.0 releases. This replaces "design records only until 0.15.0" of [PLAN-next-milestones](../PLAN-next-milestones.md).
- **First the finished move:** the remaining ports, before game servers.
- **What does not change:** old code is removed only under its ticked box (amendment of 2026-12-29), and every other rule of this record stays.

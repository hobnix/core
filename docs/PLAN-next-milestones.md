# Plan: the next milestones after the 0.15 beta (2026-12-25)

Status: **proposal**. On 2026-12-25 the owner agreed that this draft assumes one change (removing the old code moves from 0.15 to 0.16) and
chose how to fix the backup gap (#1408: a separate Rust module now) and that features get design records only until 0.15.0. Nothing else is
decided. No ADR, issue or milestone was changed. Nothing here was run on a server. Not tested on hardware yet.

## Recommendation

1. Make **0.15.0 the next small milestone**: the Rust paths ship with the old ones as the way back, after a hardware run. No new scope.
2. Close the **backup gap** (#1408) early, as a separate Rust module now. Attached volumes are not in the backup today.
3. Until 0.15.0 is out, do only ports, fixes, exception removal, tests and design records (chosen by the owner). ADR 0035 item 4 forbids new
   features, and no long-lived feature branch is kept beside the ports.
4. Keep the milestone numbers. Order 0.16 so that finishing the Rust move comes before game servers.

## State today

Read on `develop` up to `7b4aa9b` and from the issues and pull requests of hobnix/core.

- Milestone 0.15 has 37 open issues. Several are partly or largely built, so the count understates progress.
- The newest release is `v0.15.0-beta.1`. Its notes say that nothing of 0.15 has run on a real server.
- [PLAN-p8-inventory](PLAN-p8-inventory.md) counts 317 open hardware boxes for 0.15, none ticked, and says most of P8 cannot be done in 0.15.
- ADR 0035 item 10 holds 0.15.0 back until the boxes that guard the removal of old code are ticked.

## The change this plan assumes

It needs a written amendment of ADR 0035, accepted by the owner.

| Item of ADR 0035 | Today | Proposed |
| --- | --- | --- |
| 2 (scope) | 0.15 holds P0 to P8 | 0.15 holds P0 to P7 as listed in its milestone; P8 and the removal of ported old code are 0.16 |
| 4 (the #1408 fix) | written in Rust, with the port of the backup command | written in Rust as a separate module now; the port takes it over later |
| 3 and 10 (side by side) | old code goes before 0.15.0, one ticked box per group | old code goes in 0.16, under the same box rule |
| 12 (announce P8) | notes of the beta | unchanged |
| 13 (no exceptions left at 0.15.0) | all gone | unchanged, except the pool names, see "Conflicts" |

The hardware gate stays, in a new form that the amendment must name: **0.15.0 is released after the owner has run a beta on the server and the
way back was seen to work for the groups that are on by default.** The cost: two implementations live for one more release.

## The backup gap (#1408)

Chosen by the owner on 2026-12-25: **a separate Rust module now** (option 2 of the last comment on #1408).

- The module lists the file volumes of the instances in the backup, snapshots them, mounts them read only, backs them up and reports what is in,
  left out or not covered. An unreadable volume fails the run. `backup.sh` gets one call and one status line.
- Why not wait: [PLAN-p8-inventory](PLAN-p8-inventory.md) says backup creation stays bash for now, so "with the port" has no date and 0.15.0
  could ship with the gap.
- It is a fix, not a new feature (ADR 0035 item 4). It departs from the wording of item 4, so the amendment says so.
- It touches storage: the owner approves the spec, including how a restore works, before any code.
- **Assumption not checked:** files can be read from an Incus volume snapshot on ZFS. #1410 (question 5) says to try this first. Until it is
  run on the server, the fix is unproven, whatever the tests against fakes say.

## The 37 open issues of 0.15

| Group | Issues | Next step |
| --- | --- | --- |
| Record accepted; check the done criteria, then close or cut down | #1380 (ADR 0044; check the long-term graph boxes), #1379 (ADR 0045), #1340 (ADR 0042 and 0043; hardware box open) | agent checks, owner closes |
| Ports, partly built | #1339, #1429, #1430, #1431, #1432, #1433, #1434, #1435, #1436, #1437, #1440, #1441, #1443 | list what is left per issue; move the leftovers to a 0.16 follow-up, as #1814 did for #1437 |
| Buildable without hardware | #1449 (web half is merged), #1450, #1263, #1264 | build |
| Not started, needs a decision first | #1428 (name: #1381 not confirmed) | decide, then build or move to 0.16 |
| Owner decisions | #1381 (`hn`), #1383 (Python extensions), #1389 (C compiler) | answer |
| Fix, approach chosen | #1408 (separate Rust module) | write the spec, get it approved, build |
| Move to 0.16 with this change | #1445 (P8), #1267, #1268 (remove the Python fallbacks) | move; reword #1267 |
| New abilities; keep in 0.15 or move | #1125, #1126, #1129, #1219, #1269 (optional) | owner; recommended: move to 0.16 unless 0.15.1 needs it |
| Game server groundwork | #1410 (needs the owner's server), #1411 (record, can be drafted), #1412 (after #1410) | draft #1411 only |
| Epic | #1189 | stays |

Notes:

- #1264 stopped on 2026-12-10 because no release tag held `hobnix-pkg-test`. `v0.15.0-beta.1` holds it. Whether a template may pin a beta tag
  has to be read from ADR 0031 before building.
- #1125 is named as needed by Hobnix Agents (#1376, milestone 0.15.1).
- Several port issues say "before porting: the behaviour is checked on a real server". Ports were merged without that. Decide whether the box
  in the tracker replaces this criterion.

## Recent ideas against the roadmap

Found by searching all issues of hobnix/core (open and closed) and `docs/` for keywords, with selected reading. "Missing" means the search and
that reading found nothing; it is not proof.

| Idea | Status | Evidence | Proposal |
| --- | --- | --- | --- |
| Move a workload to another node | missing | no issue or plan; ADR 0013 (one owner per object) applies | draft D1 |
| One lifecycle (update, backup, clone, export, repair) | partial | #187, PLAN-app-lifecycle, #1416; no app clone, export or import (#929 is the whole server) | fold into #187 after #1416 |
| Placement | missing | #793 checks fit on one server only | draft D2 |
| Desired and actual state | partial | per area (service reconcile, changed Docker files); no general issue | no issue yet; use jobs and events, no second orchestrator |
| Full-node recovery | partial | #161, #163, #416, [backup guide](backup-and-recovery.md); #1877 covers key replacement | add a criterion to #1877 (draft D5) |
| Maintenance mode | missing | nothing found | draft D3 |
| Desktop client | missing | nothing found | draft D4 |
| Contribution readiness | covered, one conflict | ADR 0035 amendment, CONTRIBUTING.md, #1287 | draft D6 |
| Package compatibility | partial | #1265, #1250, #1379, ADR 0027 and 0045 | no new issue |
| Storage | covered | #1725 to #1741, ADR 0048 to 0051 | no new issue |
| Agents and Intelligence | covered | #1370 and #1546; #1881 to #1883, PLAN-intelligence | no new issue |
| DNS and networking | covered as records | #1525 to #1528, #1875 to #1880, PLAN-peer-network | no new issue |

## Conflicts and unchecked assumptions

| What | Detail | Needs |
| --- | --- | --- |
| Scope of 0.15 | ADR 0035 items 2 and 3 against PLAN-p8-inventory | the amendment above |
| Pool-name baseline | moved on 2026-12-14 to #1677 (milestone 0.4); ADR 0035 item 13 wants all exceptions gone at 0.15.0 | say it in the amendment |
| Sign-off | #1287 exempts the maintainer's pull requests by author; the ADR 0035 amendment of 2026-12-04 exempts bots by name and skips AI pull requests by label | close #1287 as superseded, or change the ADR |
| Storage design issues | #1729, #1730, #1731 are open; ADR 0049, 0050, 0051 are accepted | check done criteria, then close |
| Live state | ADR 0026 (database, no Redis) and ADR 0033 (one actor holds current values). No record of replicating actors between nodes | treat replication as not decided |
| Every node manager and worker | no record found | write it down before planning on it |
| Features before 0.15.0 | 0.15.1, "Storage model" and 0.16 are feature work; `develop` is 0.15 | chosen 2026-12-25: design records only until 0.15.0 |

## Hardware-only gates

- The 0.15 tracker #1397 (beta run, way back, every box).
- #1408: reading an Incus volume snapshot on ZFS, then a backup and a restore of an attached volume.
- #1410 (game server prototype), #161 (rollback), #163 and #416 (rebuild and guides), #1726 (why SnapRAID syncs stop).
- #1545 (agent acceptance run) needs the server.
- Peer sharing (0.19 tracks A and B) needs two real servers.

## Sequence

| Order | Milestone (current number) | Content |
| --- | --- | --- |
| 1 | 0.15 | ports as they are, #1408, exceptions, beta run on hardware, release |
| 2 | 0.15.1 Hobnix Agents | as planned; records #1539 to #1542 can be written now |
| 3 | 0.16, first part | P7 rest (#1438, #1439, #1442, #1444, #1814, #1847, #1860, #1866), then P8 and the removals |
| 4 | 0.16, second part | game servers, integrations, health behaviour (#1775) |
| 5 | Storage model | from #1732, after the pool and share ports |
| 6 | 0.17, 0.18, 0.19 | translations, virtualization, networking and peers, unchanged |
| 7 | Later and 1.0 | Cloud, Intelligence, dashboards, Blueprints |

0.16 has 27 open issues before anything moves into it. If it is too large for one release, the owner can split it after step 3. That would add a
number and is not proposed here. ADR 0035 item 15 names 0.16 "Game servers and autopilot", so the amendment should also name the finished move.

## Draft issues

Not created. Each needs the owner's approval. None is work for 0.15.

| Id | Title | Scope | Done when | Needs | Milestone |
| --- | --- | --- | --- | --- | --- |
| D1 | Workloads: ADR for moving an app to another node (cold) | configuration, data, dependencies, bindings, ownership change, rollback | record accepted; a failure at each step leaves one owner and a usable source | #1877, #1416, ADR 0013 and 0051 | Later |
| D2 | Placement: show where an app would fit, the person chooses | storage, CPU, memory, devices, reachability; no scheduler | record says which facts a node discloses to whom | #793, #1877 | Later |
| D3 | Maintenance mode for a node | affected workloads, no new placement, optional move | record lists what stops, what warns and how it ends | D1 for moving | Later |
| D4 | Desktop client: research | peer-network access, service discovery, several installations, no implied admin rights | a written yes or no with the access model | #1877, #1520 | Later |
| D5 | (criterion on #1877) A rebuilt server takes up its peers again | identity from backup or a new key and re-trust | tested on two installations; old key revoked | #1877 | 0.19 |
| D6 | Review the contribution rules before outside contributions open | DCO scope, AI assistance, licences, review, package publishing | decision recorded; #1287 closed or done | none | 0.17 |

## Decisions for the owner

In the order they unblock work.

| # | Question | Recommended |
| --- | --- | --- |
| 1 | Accept the amendment of ADR 0035 above? | yes |
| 2 | #1408: separate Rust module now, or wait for the backup port? | **chosen 2026-12-25: separate module now**; the spec still needs approval |
| 3 | Features before 0.15.0: design only? | **chosen 2026-12-25: yes**, and no long-lived feature branch |
| 4 | #1381: start the CLI as `hs`? | yes, as the working decision of 2026-12-12 |
| 5 | #1383: Python extensions after P8 | decide in 0.16, before P8 |
| 6 | Move #1125, #1126, #1129, #1219, #1269 to 0.16? | yes, except what 0.15.1 needs |
| 7 | #1287 superseded? | yes, close it |

## Backlog for a development session

Can start without a new decision:

0. #1408: write the spec of the separate module, including restore. Stop there until the owner approves it.
1. #1450, one exception list at a time. Pull request #1892 is open on it; do not overlap.
2. The port issues: per issue, write what is left. Build reads that are left; do not build a write or a network change without the owner's OK.
3. Check #1340, #1379, #1380, #1729 to #1731 against their done criteria and report. Do not close them.
4. #1263 (use the macro in hobnix/official), then #1264 after the ADR 0031 check.
5. Draft records as "Proposed": #1411, #1539 to #1542.
6. Fixes allowed under item 4, after checking each still happens: #1305, #1358, #1368, #1245, #1028, #846, #1324.

Needs the owner first: the code for #1408 (approval of the spec); the security issues #946, #947 and #1244 (worth an early go-ahead: they are about reading or
reaching data a user should not).

Stop and report when:

- a step writes data, changes storage, network or the firewall, and no approval for it is recorded;
- work would need an allow list, a suppression or a baseline entry;
- work would add something a person could not do with 0.14;
- "done" would need a run on hardware: add the box with `scripts/dev/hwtest.sh add` and do not tick it;
- another open pull request touches the same files.

## Not checked

- Not every issue was read in full, and code was not read to confirm what each port issue still misses.
- The bugs listed in the backlog were not reproduced, and their code was not read.
- hobnix/official and hobnix/community have no open issues or milestones; their code was not reviewed.
- The GitHub project board was not read, only issues and milestones.

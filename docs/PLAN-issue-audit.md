# Issue audit: every open issue of hobnix/core (2026-12-29)

Status: **proposal**. Nothing was closed, moved, relabelled or edited. The owner approves before any of it is done. hobnix/official and
hobnix/community had no open issues. The GitHub project board was not read.

## How far each row was checked

| Basis | What it means |
| --- | --- |
| code | the code or a generated table on `develop` was read for the point named. Nothing was run |
| record | an accepted record or plan says it |
| docs | a guide says it |
| commits | commits on `develop` name the issue. That does not show that it is done |
| text | the title and the start of the description only. The code was **not** read |

A "Keep" with basis text is not a finding that the work is still missing. It is the default.

## Summary

| Proposed action | Issues |
| --- | --- |
| Keep | 167 |
| Verify, then close | 38 |
| Keep (tracker) | 17 |
| Keep, fix | 14 |
| Close | 12 |
| Keep, with the pilot | 8 |
| Move the run to a tracker | 5 |
| Superseded | 3 |
| Keep public | 3 |
| Move to private Cloud | 3 |
| Keep, part open | 2 |
| Rewrite | 1 |
| Owner decides | 1 |
| **Total** | **274** |

## Suggested order

1. Close and Superseded: each with a comment that says what was seen.
2. Verify, then close: one pass per milestone, reading the "Done when" list against the code.
3. Move the open real-server runs into the trackers (`scripts/dev/hwtest.sh add`).
4. Cloud: create the private repository first. Moving an issue does not unpublish what was public.
5. Old milestones that are then empty: close them.

One tracker stays in hobnix/core, also for work in hobnix/official: the board and `hwtest.sh` work there. Transferring issues is not proposed.

## 0.1 — Trustworthy Foundation

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #128 | Epic: Unified Job System | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #139 | Epic: Event Architecture | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #147 | Epic: Reactive Live-state | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #159 | Epic: Reliability and Recovery | Keep | text |  |
| #161 | Run the auto-rollback on the real server and record the result | Move the run to a tracker | text | what is left is a run on a server (board rule) |
| #163 | Rebuild rehearsal in a VM from backup disk and passphrase (TODO A5) | Keep | text |  |
| #430 | Test-lab: run the install, update and restore checks in an Incus VM on the server | Keep | text |  |
| #520 | Release the core from GitHub in 0.1 (bring the release workflow of #515 to develop, prove it with a beta tag) | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #522 | Release the package repositories from GitHub (shared workflow for recipes, extensions, capabilities) | Superseded | record | one version per package and a signed index replaced repository releases (PLAN-registry) |
| #523 | CI check: a package that changed since the last tag must have a raised version | Superseded | code | `prepare-release.yml` raises versions from the `bump:` label; check that the CI check is wanted |
| #534 | VM and domain controller restore: missing guide steps, --tag host, wrong messages | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #846 | Flaky CI tests: job-step-live and dialogues (Broken pipe) | Keep, fix | text | a bug or security finding; not reproduced in this audit |

## 0.2 — Safe Updates

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #439 | CI: test develop after each merge, faster quick tests, required checks | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |

## 0.2.1 — Faster test-lab

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #712 | Test-lab: a faster run that does not grow with every roadmap step | Keep | text |  |

## 0.3 — Foundations

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #420 | Notifications: run channels, routing and the web page on a server; choose the next providers | Move the run to a tracker | text | what is left is a run on a server (board rule) |

## 0.4 — Install and Onboarding

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #173 | Epic: Installation and Onboarding | Verify, then close | text | the sub-issues are reported done; boxes of the epic are open or unchecked |
| #175 | Boot the ISO on real hardware or a VM, record what breaks | Move the run to a tracker | text | what is left is a run on a server (board rule) |
| #459 | Epic: Works on a machine that is not the author's | Keep | text |  |
| #1677 | Remove the pool-names baseline: configurable pool names (split from #1449) | Keep | text |  |

## 0.6 — App Lifecycle

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #187 | Epic: Application Lifecycle | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #613 | Interactive recipe: the wizard form's address is asked again in the dialog; a run on an existing app cannot ask again | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |

## 0.7 — Storage and NAS

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #189 | Epic: Storage Management | Keep | text |  |
| #418 | Backup target outside the house (cloud or another server) | Keep | text |  |
| #419 | Capacity alerts: further automatic mitigation levels | Keep | text |  |
| #425 | File manager: run the write checks in a VM, then switch `fileManagerWrite` on | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #460 | Take over the disks of an Unraid server in place | Keep | text |  |
| #527 | Back up only chosen parts of a container (include and exclude paths, like a .gitignore) | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #699 | hs pool bulk add as a job leaves /bulk unmounted (mergerfs ends with the job unit) | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #907 | File manager: reads take up to a minute on v0.7.0-beta.1 | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #908 | File manager: no way to see or restore the trash in the web | Keep, part open | code | no trash view or Restore button in the web interface |
| #909 | File manager: make the second pane closable (single-pane mode) | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #910 | File manager: folder size and Cancel are hard to find; hs fm alone says it does not exist | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |

## 0.8 — Extensions and Access

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #197 | Epic: Extension Protocol and SDK | Verify, then close | text | the sub-issues are reported done; boxes of the epic are open or unchecked |
| #239 | Enforce extension permissions instead of only declaring them | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #434 | Roles and API tokens: build what ADR 0012 decides | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #462 | Two-factor login and single sign-on for the web interface | Keep | text |  |
| #943 | tests/pool-bare: remove menu lists data-91/data-92 on a WSL host | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #946 | Security: viewer can list file names of sensitive shares and search backups | Close | code, record | the rows are `admin` in `sys-roles.tsv` and ADR 0012 records it; keep a hardware box |
| #947 | Security: extension confinement leaves secrets readable; no deny list for fs.write | Close | code, docs | secret paths hidden and `fs.write` refused; check the nested test, keep a hardware box |

## 0.9 — Web Components

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #191 | Epic: Component Library | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #450 | Web: move the pages to the shared components, group by group | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |

## 0.10 — Live Interface

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #480 | Epic: The interface follows events, it does not poll | Keep | text |  |
| #481 | Live state on by default, one mode, one store (decide: Redis or the state database) | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #483 | An action shows at once: rows take their pending state from the job event | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #484 | More event sources: disks plugged and pulled (udev), units that start, stop or fail (systemd) | Keep | text |  |
| #485 | End-to-end test: an action updates the open page without a reload, within seconds | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #486 | Measure the delay from "something changed" to "the browser shows it" | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #559 | Live state: named events instead of broad wake-up groups | Keep | text |  |
| #561 | Live state: collector writes documents to the state database | Close | code, commits | the follow-up of the one-store change; the old mode is gone |
| #562 | Live state: web reads topics and /api/events from the database only | Close | code, commits | the follow-up of the one-store change; the old mode is gone |
| #563 | Live state: remove the liveState option and the Redis service | Close | code | no `liveState` setting and no Redis service are left |
| #564 | Live state: one status on the Data page and in hs sys live status | Close | code, commits | the follow-up of the one-store change; the old mode is gone |
| #565 | Live state: rewrite docs for the state database | Close | code, commits | the follow-up of the one-store change; the old mode is gone |
| #566 | Live state: real-server check, a terminal change shows in the open page | Move the run to a tracker | text | what is left is a run on a server (board rule) |
| #617 | Follow-ups of the 0.1 acceptance audit: job records, event kinds, Events page | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #619 | Acknowledge a health problem (quiet until it resolves and fails again) and a notification inbox | Keep | text |  |
| #885 | Live: systemd unit state changes mark the topics of the units the interface shows | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #886 | Live: reads with a free argument follow a topic family (66 timed reads, ratchet goes down) | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #887 | Health: acknowledge with expiry, note and who; event kinds; Acknowledge button in the web | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #888 | Browser notifications for people with the page open (Notification API) | Close | code, commits | opt-in browser notifications are in `web/src`; add a hardware box |
| #896 | Jobs: plan dialog closes on Start, toasts report the job; Docker start/stop/restart as jobs | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #952 | SnapRAID: per-share skipped folders and removal limits for the parity sync | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #973 | Jobs page: list and detail side by side (about 60/40), selection stays visible without scrolling | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |

## 0.10.1 — Network Map

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #870 | Epic: Network map of this server | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |

## 0.11 — Navigation and Pages

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #427 | Mobile-friendly web interface and a read-only status page | Keep | text |  |
| #451 | Epic: Navigation and page structure | Keep | text |  |
| #452 | Web: regroup the tree (fewer groups, only places) | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #453 | Web: a page per object (disk, pool, share, instance, user) instead of a drawer with tabs | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #454 | Web: quick look as an overlay, so selecting a row never moves the list | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #455 | Web: the selected row and tab live in the address | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #457 | Web: group pages that show the state of the group, one or two main actions plus a More menu | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #487 | Accessibility: the whole interface by keyboard and with a screen reader | Keep | text |  |
| #776 | Web design: thin slice, the disk page | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |

## 0.12 — Package Pages

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #195 | Epic: Declarative WebUI | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #924 | ext-game-lobbies: lobbies card, worlds and console tab, wake link | Keep | text |  |
| #928 | ext-media-hub: media statistics, poster trigger and storage suggestions | Keep | text |  |

## 0.13.1 — Contribution Rules

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #1287 | One sign-off rule: exempt the maintainer's pull requests by author (core, official, community) | Owner decides | record | PLAN-next-milestones recommends closing it as superseded by the ADR 0035 amendment |

## 0.14 — Marketplace

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #205 | Epic: Marketplace and Ecosystem | Keep | text |  |
| #217 | Epic: Capabilities move into hobnix/official (was: Capabilities repository and channels) | Keep | record | canonical issue for the capability moves; proposed milestone 0.16 |
| #225 | Create hobnix/capabilities, move the first optional capability as a pilot | Superseded | record | by step 1 of PLAN-consolidation (#217); `hobnix/capabilities` is retired |
| #269 | Import Unraid templates and Proxmox vzdump archives | Keep | text |  |
| #474 | Marketplace as a store: cards, categories, Installed and Updates, a page per package | Keep | text |  |
| #476 | One place for updates: the system, apps and packages | Keep | text |  |
| #477 | Trust shown plainly: official or community, and a "tested on a real server" date | Keep | text |  |
| #478 | A page for every installed app, built from its manifest | Keep | text |  |
| #793 | Marketplace: a "fits this server" check from the package's declared needs | Keep | text |  |
| #923 | Game recipes: gold-standard set and a generic custom-game-server | Keep | text |  |
| #925 | hs pkg import-egg: turn a Pelican/Pterodactyl egg into a recipe draft | Keep | text |  |
| #933 | Package identity <repo>/<package>: official shorthand, scoped updates, shadowing warning | Keep | text |  |
| #934 | Exclusive capability slots: conflict check and replace flow at install | Keep | text |  |
| #1123 | Block: a live terminal (PTY) for package pages | Keep | text |  |
| #1124 | Block: a game console (RCON) for package pages | Keep | text |  |
| #1127 | Error codes: code the remaining refusals, failed job rows, German texts | Verify, then close | commits | referenced by merged work; the "Done when" list was not checked |
| #1245 | Share with a name over 41 characters cannot be deleted in the web interface ("That change is not allowed") | Close | code | an existing share may have 80 characters; adopting never makes more than 41 |
| #1250 | pkg: install an older version, hold and unhold | Keep | text |  |
| #1251 | Package page: version history, older install and held state | Keep | text |  |
| #1252 | Stats service (hobnix/stats): likes, install counts and stats.json | Keep | text |  |
| #1253 | pkg: likes, opt-in install reports and fetching stats.json | Keep | text |  |
| #1254 | Web: like button, package numbers and the opt-in for counting installs | Keep | text |  |
| #1255 | Stats service in public: VPS, stats.hobnix.dev, backup and privacy note | Keep | text |  |
| #1261 | pkg_index: three low notes from the review of #1260 | Keep | text |  |
| #1265 | Packages: requires_core as an api-level range | Keep | text |  |
| #1320 | performance: bring the CPU use with no page open to a minimum (hs-live, hs-web) | Keep | text |  |
| #1332 | Official apps state the memory and disk they need, with a source for each value | Keep | text |  |

## 0.15 — Core and Jobs

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #1267 | Move the first small Python programs to Rust | Rewrite | record | ADR 0035 amendment of 2026-12-29 and the port work changed its scope |
| #1431 | Core and Jobs P6: hobnix-web reads, plan and start, events and live updates | Keep | text |  |
| #1432 | Core and Jobs P6: hobnix-web streams, browser terminal and VM console | Keep | text |  |
| #1440 | Core and Jobs P7: port health, status, hardware, UPS, expiry and notification channels | Keep | text |  |
| #1450 | Remove the remaining rule exceptions: allow lists, debt entries and overrides | Keep | text |  |

## 0.15.1 — Hobnix Agents

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #1370 | Epic: Hobnix Agents, Claude Code works on board issues (was autopilot) | Keep | text |  |
| #1376 | Agents: Claude Code runtime and task VM, one watched task (hobnix/official) | Keep | text |  |
| #1377 | Agents: deterministic scheduler, two slots, budgets and limits (hobnix/official) | Keep | text |  |
| #1378 | Agents: API, page, settings, guide and release (hobnix/official) | Keep | text |  |
| #1543 | Agents: GitHub adapter: discovery, claim, questions and answers, pull requests (hobnix/official) | Keep | text |  |
| #1544 | Agents: agent task issue template and agent:* labels in hobnix/core | Keep, part open | code | template and labels exist; the queue of prepared issues is an owner step |
| #1545 | Agents: acceptance run, two agents on hobnix/core issues unattended | Keep | text |  |
| #1935 | Agents: the built-in CA list does not use a private CA of the server | Keep, fix | text | a bug or security finding; not reproduced in this audit |

## 0.16 — Game servers

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #918 | Capability interface ingress.port_forward and overridable [[ports]] per instance | Keep | text |  |
| #1189 | Epic: Rust as the main language | Keep | text |  |
| #1219 | Fast cache-aware plans, and every change a job | Keep | text |  |
| #1268 | Remove job-record.py and its fallback | Keep | text |  |
| #1269 | SDK: derive package permissions from code (optional) | Keep | text |  |
| #1383 | Python extensions once Python leaves the server image: keep, package-provided or end | Keep | text |  |
| #1409 | Epic: Game servers and the recipe foundation | Keep | text |  |
| #1410 | Game servers: prototype Enshrouded in a disposable container | Keep | text |  |
| #1412 | Game servers: ADR for the app description and integrations per instance | Keep | text |  |
| #1413 | Game servers: core operations for instances, services and logs | Keep | text |  |
| #1414 | Game servers: volume operations in the core and volumes in the web interface | Keep | text |  |
| #1415 | Game servers: volume snapshots, retention, backup and schedule | Keep | text |  |
| #1416 | Game servers: app backup and restore, download and upload | Keep | text |  |
| #1417 | Game servers: app description, instance records, integrations and instance secrets | Keep | text |  |
| #1418 | Packages: follow renamed_from when a package is renamed | Keep | text |  |
| #1421 | Game servers: recipe runner in the core | Keep | text |  |
| #1422 | Game servers: recipe SDK hobnix-pkg-recipe | Keep | text |  |
| #1423 | Game servers: extension game-servers (hobnix/official) | Keep | text |  |
| #1424 | Game servers: recipe enshrouded (hobnix/official) | Keep | text |  |
| #1438 | Core and Jobs P7: port services, ports, gateway and networking | Keep | text |  |
| #1439 | Core and Jobs P7: port remote, peers, nodes, VPS and the deck | Keep | text |  |
| #1442 | Core and Jobs P7: port shares, snapshots, cache and the file manager | Keep | text |  |
| #1444 | Core and Jobs P7: port pools, disks and storage state (last) | Keep | text |  |
| #1445 | Core and Jobs P8: remove sys, web-serve.py and Python | Keep | text |  |
| #1452 | Multi-step recipes in the Rust SDK, and cancel with revert | Keep | text |  |
| #1514 | Epic: Integrations and data providers | Keep | text |  |
| #1517 | Integrations: ADR for the integration model and lifecycle (package kind or recipe block) | Keep | text |  |
| #1518 | Integrations: ADR for the data contract (typed state, events, sync, history) | Keep | text |  |
| #1546 | Epic: Hobnix Agents after 0.15.1 (orchestration, runtimes, forges, workers) | Keep | text |  |
| #1674 | hobnixd: the extension host and the ext-* live topics (split from #1341) | Keep | text |  |
| #1775 | Health and notifications: the new behaviour of ADR 0044 (after the P7 port) | Keep | text |  |
| #1814 | Core and Jobs P7 follow-up: what stays on the scripts, and the dc changes | Keep | text |  |
| #1847 | 0.16 follow-ups from the package-manager port (#1436) | Keep | text |  |
| #1860 | backup config restore to Rust together with state_put.py (#1443 follow-up) | Keep | text |  |
| #1866 | #1434 operations (plan/start): apps, ct-change, recipe-change, mac | Keep | text |  |
| #1896 | backup: port what stays on the scripts after 0.15 (#1443 follow-up) | Keep | text |  |
| #1897 | Docker, ISO, blueprints and presets: port what stays on the scripts after 0.15 (#1435 follow-up) | Keep | text |  |
| #1909 | hobnix-web: move API tokens, VM console, proxy status and background threads off Python | Keep | text |  |
| #1913 | Config, setup, release, system and logs: port what stays on the scripts after 0.15 (#1441 follow-up) | Keep | text |  |
| #1914 | Package operations: progress messages, reads, secret inputs, timer starts, input forms, volume targets | Keep | text |  |
| #1966 | Core and Jobs P6 follow-up: port the VM console to hobnix-web | Keep | text |  |

## 0.17 — Translations

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #490 | Epic: Translations (English is the base, the web interface is translated, German first) | Keep | text |  |
| #492 | Web: one catalog file per language, English as the base, a check that nothing is missing | Keep | text |  |
| #493 | Web: translate the page bodies to German, completely | Keep | text |  |
| #494 | Packages: titles and web texts per language in the manifest, no shell catalogs | Keep | text |  |
| #1382 | German in the remaining bash scripts once the Rust CLI is English only | Keep | text |  |
| #1902 | Review the contribution rules before outside contributions open | Keep | text |  |

## 0.18 — Virtualization

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #199 | Epic: Incus and VM Management | Keep | text |  |
| #260 | VM hardware step: GPU and PCIe passthrough, network bridge | Keep | text |  |
| #261 | Graphical VM console (VNC or SPICE) next to the serial console | Keep | text |  |
| #262 | Hobnix-in-Hobnix test harness: nested instances from the ISO | Keep | text |  |
| #929 | hs twin: clone a server's configuration into a local VM for rehearsal | Keep | text |  |
| #930 | Test-lab fault injection: broken unit, bad route, degraded disk | Keep | text |  |

## 0.19 — Networking and Multi-node

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #201 | Epic: Networking and edge | Keep | text |  |
| #421 | Node: a remote server owned by someone else as a read-only node | Keep | text |  |
| #422 | Edge role: rehearse on a VM or a spare VPS | Keep | text |  |
| #919 | router-unifi: port forwards on a UniFi gateway as an ingress.port_forward provider | Keep | text |  |
| #921 | edge-ports: VPS edge node with protocol-aware stubs and wake events | Keep | text |  |
| #922 | Demand-driven hibernation: idle timeout, wake on connect, snapshot before restart | Keep | text |  |
| #1419 | Ingress: ADR for changing ports on a node (VPS policy, key, lease) | Keep | text |  |
| #1420 | Ingress: edge-ports as a provider for VPS forwarding | Keep | text |  |
| #1525 | Networking: ADR for service exposure and network groups | Keep | text |  |
| #1526 | Networking: ADR for HTTP ingress on an edge node and Cloudflare Tunnel as a provider | Keep | text |  |
| #1527 | Networking: ADR for one edge node shared by independent installations | Keep | text |  |
| #1875 | Peer network: record the terms and the disclosure rule (connected is not trusted) | Keep | text |  |
| #1876 | Peers: merge the paired-server registry and the node registry | Keep | text |  |
| #1877 | Peers: trust state, removal and key replacement; pairing alone grants nothing | Keep | text |  |
| #1878 | Federation: read-only dataset sharing with a paired node (grant, attach, revoke) | Keep | text |  |
| #1879 | Apps: a recipe declares the dataset it needs, filled by a local or a remote dataset | Keep | text |  |
| #1880 | Names and addresses: write the plan (DNS capability, local zones, AD DNS, LANCache) | Keep | text |  |

## 1.0 — Stable Ecosystem

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #268 | WebUI package builder: create, edit and package from the browser | Keep | text |  |
| #479 | Bundles: install several apps that belong together in one go | Keep | text |  |
| #489 | A public website: landing page and the documentation outside the repository | Keep | text |  |
| #495 | Epic: Blueprints: pick what the server is for and get it set up in one run | Keep | text |  |
| #917 | Epic: 1.0 showcase: game edge, media hub, PC twin, flight recorder | Keep | text |  |
| #931 | Flight recorder: redacted diagnostic bundle and prefilled issue (capabilities/feedback) | Keep | text |  |
| #932 | Flight recorder: authenticated submission and rollback post-mortem draft | Keep | text |  |
| #1256 | Website: package pages with version history, likes and install counts | Keep | text |  |
| #1257 | Open on my server: website button and a stable package address in the web interface | Keep | text |  |

## No milestone

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #955 | Hardware test: 0.1 — Trustworthy Foundation | Keep (tracker) | text |  |
| #956 | Hardware test: 0.2 — Safe Updates | Keep (tracker) | text |  |
| #957 | Hardware test: 0.3 — Foundations | Keep (tracker) | text |  |
| #958 | Hardware test: 0.4 — Install and Onboarding | Keep (tracker) | text |  |
| #959 | Hardware test: 0.5 — Capabilities Repository | Keep (tracker) | text |  |
| #960 | Hardware test: 0.6 — App Lifecycle | Keep (tracker) | text |  |
| #961 | Hardware test: 0.7 — Storage and NAS | Keep (tracker) | text |  |
| #962 | Hardware test: 0.9 — Web Components | Keep (tracker) | text |  |
| #989 | Hardware test: 0.8 — Extensions and Access | Keep (tracker) | text |  |
| #990 | Hardware test: 0.10 — Live Interface | Keep (tracker) | text |  |
| #1028 | Web: adding a share from the terminal does not refresh the open page | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #1047 | Hardware test: 0.10.1 — Network Map | Keep (tracker) | text |  |
| #1051 | Web: network map keyboard navigation does not work on a real server | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #1062 | Hardware test: 0.11 — Navigation and Pages | Keep (tracker) | text |  |
| #1063 | Hardware test: 0.12 — Package Pages | Keep (tracker) | text |  |
| #1137 | Hardware test: 0.13 — Package Registry | Keep (tracker) | text |  |
| #1143 | Show and set password expiry in People/Users (also on user creation) | Keep | text |  |
| #1144 | Jellyfin password reset URL: ad-selfservice takes userId and userName | Keep | text |  |
| #1145 | Containers on other nodes do not trust the domain CA: LDAPS from Jellyfin fails | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #1147 | GPU for Incus containers: hs ct <ct> gpu and a web setting (NVIDIA and Intel/AMD) | Keep | text |  |
| #1244 | backup restore: canonicalise --to once; restore ct / --to / follow links planted by container or share users | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #1275 | Epic: Private access for apps, provider-neutral (first provider: Tailscale) | Keep, with the pilot | record | touches `tailscale`; plan with step 1 of PLAN-consolidation |
| #1276 | Recipes stalwart and livekit: needs=tailscale switches on the server's Tailscale and rebuilds | Keep, with the pilot | record | touches `tailscale`; plan with step 1 of PLAN-consolidation |
| #1277 | Capability interface app-private-access: manifest, provider verbs, fake-provider contract test | Keep, with the pilot | record | touches `tailscale`; plan with step 1 of PLAN-consolidation |
| #1278 | Tailscale capability: separate switches for the server and for apps, safe upgrade | Keep, with the pilot | record | touches `tailscale`; plan with step 1 of PLAN-consolidation |
| #1279 | Warn when a capability needs an interface that is not active (edge and private access) | Keep, with the pilot | record | touches `tailscale`; plan with step 1 of PLAN-consolidation |
| #1280 | hs ct private-access: switch an app's private access on and off through the provider | Keep, with the pilot | record | touches `tailscale`; plan with step 1 of PLAN-consolidation |
| #1281 | Recipes declare private access (offer, required, no); ask at install | Keep, with the pilot | record | touches `tailscale`; plan with step 1 of PLAN-consolidation |
| #1282 | App page: private access status, on and off, sign-in link | Keep, with the pilot | record | touches `tailscale`; plan with step 1 of PLAN-consolidation |
| #1283 | livekit: ask how clients reach it (directly or through a relay); private access only for the relay | Keep | text |  |
| #1284 | livekit: pin both images instead of latest | Keep | text |  |
| #1305 | pkg: an installed package whose tree hash differs from the index but whose version is the same is never refreshed | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #1324 | tests/adopt.sh fails now and then: the disk is still mounted when the test mounts it again | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #1358 | Starting, stopping and cancelling app jobs: missing refresh, audit lines and final record state | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #1366 | Hardware test: 0.14 — Marketplace | Keep (tracker) | text |  |
| #1368 | Extension services: stderr is thrown away, although the record says it goes to the journal | Keep, fix | text | a bug or security finding; not reproduced in this audit |
| #1397 | Hardware test: 0.15 — Core and Jobs | Keep (tracker) | text |  |
| #1491 | Federation: ADR for the node model, identity, ownership and trust | Keep | text |  |
| #1492 | Federation: ADR for node communication and how capability operations are carried | Keep | text |  |
| #1493 | Federation: ADR for remote operations, peer permissions and remote jobs | Keep | text |  |
| #1494 | Federation: ADR for network connectivity providers | Keep | text |  |
| #1528 | Federation: ADR for discovery and advertisement of resources | Keep | text |  |
| #1918 | Hardware test: 0.15.1 — Hobnix Agents | Keep (tracker) | text |  |
| #1933 | Git reads: read the trusted keys from a root-owned copy (ADR 0047) | Keep, fix | text | a bug or security finding; not reproduced in this audit |

## Documentation

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #207 | Epic: Documentation and Community | Keep | text |  |
| #271 | Funding: GitHub Sponsors and OpenCollective | Keep | text |  |
| #416 | Work through every guide on a real server and record the date | Move the run to a tracker | text | what is left is a run on a server (board rule) |

## Later — after 1.0

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #203 | Epic: Federated Hobnix nodes | Keep | text |  |
| #920 | Router providers for OPNsense, OpenWrt and UPnP (ingress.port_forward) | Keep | text |  |
| #977 | Epic: Build the web components on UI SDK behaviors (evaluate, then migrate) | Keep | text |  |
| #1099 | Overview: build your own dashboard from system cards and package cards | Keep | text |  |
| #1515 | Epic: Dashboards | Keep | text |  |
| #1516 | Epic: Hobnix Cloud and Fleet View | Keep public | text | what a node offers to Cloud, or shared code |
| #1519 | Dashboards: ADR for data providers and widgets | Keep | text |  |
| #1520 | Cloud: ADR for the Cloud API, and how Cloud reaches a node through the Core API | Keep public | text | what a node offers to Cloud, or shared code |
| #1521 | Cloud: ADR for accounts, fleets, node registration and permissions | Move to private Cloud | text | commercial or account design; the text is already public here |
| #1522 | Cloud: research whether Cloud can replace a public admin page | Move to private Cloud | text | commercial or account design; the text is already public here |
| #1523 | Cloud: research a shared UI package hobnix/ui for the web interface and Cloud | Keep public | text | what a node offers to Cloud, or shared code |
| #1524 | Cloud: research hosted services and the business model (hosted edge, <name>.hobnix.dev) | Move to private Cloud | text | commercial or account design; the text is already public here |
| #1881 | Epic: Hobnix Intelligence (local assistant, analyst and security agents; fleet view in Cloud) | Keep | text |  |
| #1882 | Intelligence: ADR for agents using the core operations (roles, approval, untrusted input, models) | Keep | text |  |
| #1883 | Security events: detect suspicious sign-ins and account changes without AI | Keep | text |  |
| #1901 | Workloads: ADR for moving an app to another node (cold) | Keep | text |  |

## Storage model

| Issue | Title | Action | Basis | Note |
| --- | --- | --- | --- | --- |
| #1725 | Epic: Storage model, a small capability with addons | Keep | text |  |
| #1726 | Diagnose why scheduled SnapRAID syncs stop | Keep | text |  |
| #1729 | ADR: addon contracts (filesystem, protection, access) and the operation journal | Close | record | ADR 0049, 0050 and 0051 are accepted (2026-12-17) |
| #1730 | ADR: datasets, placement and app storage requirements | Close | record | ADR 0049, 0050 and 0051 are accepted (2026-12-17) |
| #1731 | ADR: storage federation and authorization | Close | record | ADR 0049, 0050 and 0051 are accepted (2026-12-17) |
| #1732 | Core extension points for storage addons (filesystem, protection, access) | Keep | text |  |
| #1733 | Move SnapRAID out as the capability storage-snapraid | Keep | text |  |
| #1734 | SnapRAID preflight classification, change-driven schedule and app quiesce | Keep | text |  |
| #1735 | Operation journal for pool and data-moving operations | Keep | text |  |
| #1736 | Protection state per share and pool | Keep | text |  |
| #1737 | Dataset object over the share, with placement tiers | Keep | text |  |
| #1738 | Recipes declare storage requirements; hooks quiesce and resume | Keep | text |  |
| #1739 | storage-nfs: NFS export as an access addon | Keep | text |  |
| #1740 | Federation: read-write remote dataset with one writer | Keep | text |  |
| #1741 | Storage advisor: deterministic rules first | Keep | text |  |

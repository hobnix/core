# Plan: network-first, one library on two servers, availability (2027-01-02)

Status: **plan for the owner's review**. Nothing is built, no issue is filed, nothing was run. Not tested on hardware yet.

Source: an architecture handover written outside the repository ("Network-First Architecture & Distributed Infrastructure"). This plan says what
of it exists, what is new, which accepted records it collides with, and an order to build it in. It extends [PLAN-peer-network](PLAN-peer-network.md)
and does not replace its tracks.

## Decisions of the owner (2027-01-02)

1. **Replication, failover and a shared namespace are wanted before 1.0.** This reopens the positioning in [roadmap.md](roadmap.md) ("out of scope
   before 1.0: clusters with shared state, high availability, live migration"), ADR 0013 decision 6 (no failover) and ADR 0051 FA12 (no shared
   multi-writer namespace). Each needs a new record before code; until then the old records stand, and
   `roadmap.md` is unchanged.
2. **The media goal is one distributed library** across two servers, not only one server reading the other.
3. Plan first. Issues are filed after the owner has read this.

## Verdict

- The direction fits. The resource model, "connected is not trusted", sharing by grant, away is not deleted, jobs, events and plan-before-change
  are already recorded, partly built.
- The goal does **not** need a distributed filesystem or two writers on one file. One folder tree can be made of two parts, each written only by
  the server that owns it. That keeps "one owner per object" (ADR 0013) and avoids merge conflicts.
- The hard part is not placing files. It is what the apps do when a server is away, and who may take over when two servers cannot tell which of them
  failed.
- "Before 1.0" adds two milestones and a few records. It is the largest addition to the roadmap since the Rust move.

## What exists

| Handover | Today |
| --- | --- |
| Network, node membership | `hs node` (status pull only), pairing by code; one registry decided, not built (#1876) |
| Trust and grants | ADR 0051 accepted; #1877, #1878 |
| Network UI | remote nodes are tree roots; network map; no network scope |
| Remote datasets | read-only SMB (`hs remote`), can be attached to an instance |
| Placement, replication | ADR 0050 has tiers and a `Replica` idea on the model side; nothing across nodes |
| Storage, SnapRAID | #189, #1725 to #1741 |
| Jobs, events, activity | ADR 0004, 0005, 0034; network-wide view missing |
| Change preview | plan and start of core operations (ADR 0036); no transfer estimate |
| App dependencies | `needs` and `uses` in `package.toml`; #1879 (dataset a recipe needs), #1738 |
| Gateway, names | Traefik and Zoraxy providers; DNS is track D (#1880) |
| Cloud | #1516 to #1524; decided: optional, talks only through the Core API |
| Shared UI | #1523, research only; no repository |

## Corrections to the handover

| It says | Repository |
| --- | --- |
| "Tokio actor-based replicated state" exists | One actor holds current values on one node (ADR 0033). Nothing replicates between nodes |
| `hobnix/ui` is planned | A research question (#1523) |
| `hobnix/recipes` is replaced by `official` | Yes for apps. The core's CLAUDE.md still names `hobnix/recipes` and `hobnix/extensions` |
| Snapshot before SnapRAID sync | ext4 has no snapshots; only a filesystem that has them can do this |
| Administrator scopes per resource | ADR 0012 has roles; per-resource scopes need #1493 |

## Model

- **Network:** the set of nodes a node has trusted, as that node records it. There is no shared copy of network settings. A name such as "Family"
  is a label each node keeps. A node is in one network at first.
- **Ownership:** every pool, dataset, app and policy has one owner node. A "network policy" for a library is a set of rules each owner accepted.
- **Network page:** the reader's view of its trusted peers, with the age of every value (ADR 0013 decision 5). An action on a remote resource is a
  request to its owner. One server alone sees no scope selector.
- **Permissions:** a grant is per node and dataset (ADR 0051 FA1). It never grants administration.

## One library from two servers

Example: `media` on both. Each server keeps its own `media` share and grants the other one read access.

```
server A sees:  library/  =  A:media (read-write)  +  B:media (read-only mount)
server B sees:  library/  =  B:media (read-write)  +  A:media (read-only mount)
```

The union would be mergerfs, which Hobnix already uses for `/bulk`. Reading a file that is local stays local. New files go to the local part.
**Not verified:** mergerfs over an SMB mount, and over `/bulk`, which is mergerfs itself.

| Step | What a person gets | Needs | New record |
| --- | --- | --- | --- |
| L0 | Jellyfin on each server shows both folders in one library, by hand | `hs remote` as built | none |
| L1 | One path per server holds both parts; apps see one tree | #1877, #1878, union capability | namespace (narrows FA12) |
| L2 | One download stack; a policy says where a title should live | L1, jobs | placement |
| L3 | Selected folders exist on both (replication) | L2 | replication and deletion retention |
| L4 | Upgrade, rename and delete work for a file the other server owns | L2 | requests to an owner (ADR 0013, decisions of 2026-12-27: "no for now") |

**Moving a file without a write grant (L2).** The download stack runs on server A. The file is imported into A's part. If the policy says B:

1. B reads the file through its read grant on A and copies it into B's part.
2. B checks size and hash.
3. A sees the file in B's part and removes its own copy.

Only the owner writes and deletes. Replication (L3) is the same copy without step 3. An interrupted copy leaves the source untouched.

**L4 is the price of that.** Radarr on A cannot delete or rename a file that B owns, so a quality upgrade fails there. A needs a narrow request
("delete this file of this dataset") that B checks against its policy. Until L4 exists, upgrades of moved titles do not work.

**Rules that must hold before L1 is used with Radarr or Sonarr:**

- A server that is away must not look like deleted files (ADR 0051 FA7 b). In a union its files simply vanish from the tree. Hobnix therefore
  stops the apps that manage the library, and Jellyfin's scan, while a part is not `Present`. This is the first thing to test.
- Downloads and the library stay on one filesystem part, or imports copy where they hardlink today.
- SnapRAID: a move is a deletion on the source array. Sync and moves are ordered by the operation journal (#1734, #1735).
- Changes made on the other server are not announced over SMB; libraries need a scheduled or triggered scan (not verified).

## Availability

Order, each step useful by itself:

| Step | Content |
| --- | --- |
| A1 | A recipe says how it can be deployed: single, active and standby, or several instances. Nothing is offered that it does not say |
| A2 | Move an app while stopped (#1901), with the way back |
| A3 | Standby: the app's state is copied on a schedule. The data lost at a takeover is what changed since the last copy, and the page shows that age |
| A4 | Manual takeover: a person confirms, typing the node name, that the other server is off |
| A5 | Automatic takeover: a witness (the VPS) gives one server a lease. A server that loses its lease stops the app itself. No lease, no start |

Two servers alone cannot do A5: a cut link looks the same as a dead server. The witness is a new role for the edge node, which ADR 0013 rejected as
a voter, so its record must say what a compromised witness can do (stop or allow a takeover; it holds no data and no key to a server).
A takeover also means your app and its secrets run on the other owner's hardware. Both owners have to agree to that per app.

## Records to write, in order

| Record | Supersedes | Blocks |
| --- | --- | --- |
| Node model, identity, trust (#1491) | ADR 0013 decisions 2, 4, 10 as that issue says | 0.19 |
| Positioning before 1.0 | the "out of scope" line of roadmap.md | filing L and A work as build issues |
| Distributed library and namespace | nothing; narrows ADR 0051 FA12: a shared tree with one writer per part is planned, two writers stay ruled out | L1 |
| Placement, replication, deletion retention | none | L2, L3 |
| Requests to an owner | ADR 0013, decisions of 2026-12-27: changes to a remote node, "no for now" | L4 |
| Takeover, lease and witness | ADR 0013 decision 6 and option B's verdict | A4, A5 |

## Milestones

Proposed. Numbers and names are the owner's.

| Order | Milestone | Content |
| --- | --- | --- |
| 1 | 0.15, 0.15.1, 0.16, 0.16.1 | unchanged. ADR 0035: design records only for all of this until 0.15.0 |
| 2 | Storage model | unchanged; the library needs datasets and the journal |
| 3 | 0.19 Networking | peer tracks A to C as planned, plus the network page |
| 4 | **0.20 Distributed library** (new) | L1 to L4 |
| 5 | **0.21 Availability** (new) | A1, A3 to A5 (A2 is #1901) |
| 6 | 1.0 | unchanged, after 0.21 |

L0 needs no milestone. It is a run on the two real servers and the cheapest test of whether streaming from the other house is good enough.

## Issues to file after review

| Title | Milestone |
| --- | --- |
| Epic: Network-first (links #203, #201, #1725) | 0.19 |
| Network page: scope, peers with age, no selector on a single server (ADR) | 0.19 |
| Run: one Jellyfin library from two servers over `hs remote` (L0), record speed and what happens when one is off | 0.19 |
| Record: positioning before 1.0 | 0.19 |
| Epic: Distributed library | 0.20 |
| Record: distributed library and namespace | 0.20 |
| Spike: mergerfs over an SMB mount, and what apps see when it drops | 0.20 |
| Record: placement, replication, deletion retention | 0.20 |
| Record: requests to an owner | 0.20 |
| Epic: Availability | 0.21 |
| Record: deployment strategies a recipe declares | 0.21 |
| Record: takeover, lease and witness | 0.21 |

Existing issues to move: #1491 to 0.19 (open question of PLAN-peer-network), #1901 to 0.21. #1740 (write grants) is not needed by this design.

Not filed, kept as ideas: search across the network, request-based placement from Seerr (check what its API can do first), Silo as a second media
server (not evaluated here), health-aware routing at the gateway (after A4), recommendations (PLAN-intelligence).

## Open questions for the owner

| # | Question | Recommended |
| --- | --- | --- |
| 1 | Which server runs the download stack? | the one with more free space, so fewer files move |
| 2 | Does your cousin agree to read access to all of `media`, and later to requests that delete files there (L4)? | ask before L1 and again before L4 |
| 3 | Is 0.21 a condition for 1.0, or may 1.0 ship with manual takeover (A4)? | A4 for 1.0, A5 after |
| 4 | Two new milestones as above? | yes |

## Not verified

Nothing was run. Not checked: mergerfs over SMB; Jellyfin, Radarr and Sonarr on a union; throughput between the two houses; Silo; the Seerr API.
The storage sizes of the handover (16 TB and 40 TB HDD, 4 TB and 8 TB SSD) were not checked against the servers.

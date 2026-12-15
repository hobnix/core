# Plan: storage as a capability with datasets, providers and a maintenance orchestrator (2026-12-15)

Status: **proposal; one direction set by the owner (2026-12-15): storage is a small core capability, and everything technology-specific is an addon
(SMB, NFS, SnapRAID, XFS and the other filesystems).** The rest is not decided. Compares an external research handover ("Hobnix Storage Architecture", a planning session, not part of the
repository) with what the code does on branch `develop` today, and orders the work. Read from the code, nothing was run; Not tested on hardware yet.
Related: [PLAN-storage-nas.md](PLAN-storage-nas.md) (0.7 epic #189), [PLAN-remote-shares.md](PLAN-remote-shares.md), [PLAN-portable-install.md](PLAN-portable-install.md)
(epic #459, configurable pool names), [PLAN-core-daemon.md](PLAN-core-daemon.md) (step P7, #1444), ADR 0035 (0.15 is the Rust release), epics #203
(federated nodes) and #201 (networking).

## The rule that shapes everything

ADR 0035 items 1 and 4: **0.15 moves code to Rust and adds no product feature.** Storage is step P7, last, "agreed with the owner before building",
behaviour checked on a real server first, characterization tests first. So the handover is not a 0.15 feature list. For 0.15 it can give three things:
design records, a domain model the Rust port is shaped around, and bug work on the SnapRAID problem. Everything else is a later milestone.

## What exists today (read 2026-12-15)

| Handover idea | Today | Verdict |
| --- | --- | --- |
| Storage as a capability | `capabilities/storage` is a NixOS module switch (`role = homeserver`); the logic is `scripts/*.sh` (`manage-pool.sh` 1585 lines, `bulk-mount.sh`, `bulk-sync.sh`, `share-*.sh`, `disk-*.sh`) behind `hs pool`, `hs disk`, `hs share`. `capability.toml` has `provides = []`. ZFS, SnapRAID, mergerfs, LUKS, restic tools and the share code are all in this one module | One block. The split into addons exists in two places only: `samba` and `backup` are their own capabilities with `requires = ["storage"]` |
| Arbitrary pool names | `pools = { name = { role = "data"\|"apps", kind = "zfs"\|"snapraid" } }` is in the schema; without it the two classic rows `bulk` and `fast` derive from `bulkType`. Code still names `bulk` and `fast` in 99 files (689 matches, `tests/pool-names-ratchet.tsv`; #1677, epic #459 steps 3 to 7) | **Half built.** Names are configurable on paper, not in code |
| Pool roles, characteristics, capabilities | Two roles (data, apps), two kinds (zfs, snapraid). No tags, no capability flags; behaviour is `if kind == ...` in scripts | Missing. The `kind` is the nearest thing to a provider |
| Providers (ZFS, Btrfs, XFS, ext4) | ZFS and SnapRAID+mergerfs are the two layouts. xfs, ext4 and btrfs only exist as member file systems inside SnapRAID (adoption accepts them); the capability's tool list includes `btrfs`, `xfs_admin` | Both are wired into core scripts (`if kind == ...`). Under the split, each becomes an addon behind one contract (see "The split") |
| Datasets as primary abstraction | The **share** is the unit: one ZFS dataset or folder per share (`bulk/shares/<name>`, `fast/<kind>/<name>`), Samba exports it, `hs share ... rename\|cache\|perm\|snapshot`. Containers get folders through Incus devices (`raw.idmap` on SnapRAID); volumes via `hs ct <name> storage add <pool>` | Share = dataset + export fused. No placement, no protection policy per dataset |
| Placement tiers | Fixed: shares on data pool, SSD shares on `fast`, per-share upload cache (`hs share cache`, `scripts/cache-mover.sh`) | No selectors, no locality |
| Stable logical paths | `/bulk/...` for shares (mergerfs view), `/mnt/bulk/pool` for the real disks. Disk paths from `scripts/lib/bulkpath.sh` only | **Good base**: the mergerfs view already is a stable namespace over several disks |
| Managed staging vs cache | The upload cache **is** a write-back cache: writes land on SSD, a mover copies later; `space:cache-backlog` alert | Conflicts with handover 7.2 ("do not build a hidden write-back cache"). Keep, but show state (see protection state) |
| SnapRAID safety | `bulk-sync.sh`: lock `/run/hs-bulk.lock`; refuses when a member is not mounted (checked after the lock); `snapraid diff`, **removal limit per share** (`syncMaxRemoved` 100, `syncMaxRemovedPercent` 1, `hs share <s> parity limit`, #952); zero-size check; `sync -E` only for deliberate disk removal; pause file `/run/hs-bulk.paused` set by `autoMitigate`; `hs storage incident pause\|resume` freezes writing apps | **Most of 10.1 exists.** Missing: classification (expected / suspicious / uncertain), reasons shown to the person, "empty mount" as its own check beyond not-mounted, app quiesce **before** a sync, change-driven schedule (`syncEveryHours` is a fixed list), native SnapRAID snapshots (version not checked) |
| Sync and scrub separate | Separate timers, scrub under the same lock | Exists. Whether coverage (what the last scrub really checked) is shown: not verified |
| Maintenance orchestrator | Locks (`rust/hobnix-core/src/locks.rs`, mirrored by `lib/bulklock.sh`), job records (ADR 0034/0038/0043), events, health check, incident pause, `autoMitigate` | **The pieces exist, scattered.** No single ordered workflow per operation, no durable step journal for a pool operation, no recovery state "recovery-required" |
| Protection state | `backup --state`, `share-parity.sh`, health problems | Per mechanism, no one model (available / staged / pending / protected / degraded) |
| App storage requirements | Recipes (repo hobnix/recipes, **not read** for this page) place their own paths; `[app.backup]` in the manifest | Missing as a declarative contract; recipes need a read before the schema is drawn |
| SMB | Samba on shares, AD or local, per-user ACL (`hs manage-shares`, `share-perm.sh`) | Exists. Export is part of the share, not a separate object |
| **NFS** | No mention anywhere in the tree | Missing entirely |
| Federation | `hs remote`: **read-only SMB 3 mounts** of another server's share, login per server, pairing by short-lived code built in Rust (`rust/hobnix-core/src/pair.rs`, PLAN-remote-shares); node link over SSH (`status` only); epics #203, #421 | A first step. Read-only, one share at a time, SMB not NFS, no write path, no shared namespace |
| Durable journal for data movement | `hs disk <m> move`, `hs pool ... replace\|remove --drain`, file manager copy and move run as jobs with checksums; interrupted-at-every-step recovery tests: not found | Unknown. Needs a read of `disk-move.sh`, `pool-change.sh` before any claim |
| Storage Advisor | `capacity.sh` forecasts (`forecast:<volume>`, SSD wear), mitigation levels (#419) | Rules layer exists in part; no advisor |

## Where the handover is right, wrong or too early

- **Right, and already partly true:** datasets over shares, no hardcoded fast/bulk, protection and availability are different things, SnapRAID is not
  continuous protection, preflight before sync, one orchestrator instead of cron jobs, remote data that is away is never "deleted", every data-moving
  step crash-tested.
- **Direction confirmed by the owner: split, to reduce bloat.** My first draft asked whether SnapRAID is an extension or a pool layout; the owner
  answered: storage is the capability, SMB, NFS, SnapRAID and XFS (and the other filesystems) are addons. The risk is not the split but its
  seam: today SnapRAID is entangled with the pool (mergerfs view, the bulk lock, `bulk-mount.sh` finding members by label, `sync -E` on removal),
  so "SnapRAID as an addon" means the core needs a real extension point before the code can leave it (next section).
- **A conflict.** Handover 7.2 wants no silent write-back cache. The upload cache exists and is used. The ADR must keep it and make its state visible
  ("on SSD, not yet on the pool" is the staged state) rather than remove it.
- **The hardest claim: dataset across nodes (phase 6).** One logical namespace over disks of two owners, with writes, hardlinks that do not cross
  filesystems and no consistency model. Do not plan beyond an ADR. The achievable step is "consume a remote dataset read-only, and read-write over
  NFS with the owner node as the only writer".
- **NFS-first for federation.** Plausible (uid mapping is the cost, handover question 18) but today's pairing and mounts are SMB. Keep SMB working,
  decide NFS in the federation ADR.
- **Safety bar for the user's problem.** The handover asks to *investigate* why scheduled syncs stop, not to loosen limits. Today's limits are the
  likely trigger (defaults 100 files / 1 %; files moved between disks count as removed; the cache mover and media imports move files). That is a
  hypothesis from reading `bulk-sync.sh`, not a finding. It needs the real `snapraid diff` output of failed runs from the server.

## The split (owner direction, 2026-12-15)

**Core `storage` keeps only what no technology owns:** disk discovery and identity, health and SMART, pool and dataset records, the storage lock,
the operation journal, protection state, events, the API (`sys` rows and web pages), and the contracts below. It does not know ZFS, SnapRAID or
Samba by name.

**Addons are capabilities, not a new package kind** (owner, 2026-12-15: a fourth kind "addon" was considered and dropped). An addon is a capability
named `storage-<thing>` (`storage-xfs`, `storage-snapraid`, `storage-nfs`) whose manifest says `requires = ["storage"]` and `provides = ["<slot>"]`.
Everything needed exists: `kind = "provider"` with `provides` and a variant contract in `scripts/providers/<capability>/<variant>.sh` (as
`docker-manager` and `network`), `requires` between capabilities (as `samba` and `backup`), and capability packages with a Nix module that `hs pkg`
vendors under a lock (PLAN-capabilities-repo.md). PLAN-packages.md already moves storage, incus, samba and the rest into `hobnix/official`, so the
addons go there too and a server works with any subset. A new package kind would need a new loader, lock, registry rule and docs; this needs none.
Three slots:

| Slot | Contract (what core asks) | Addons |
| --- | --- | --- |
| `storage.filesystem` (provider) | discover, inspect, create, mount, unmount, resize, destroy, health, **capabilities** (snapshots, quotas, checksums, redundancy; never guessed from a tag) | `zfs`, `xfs`, `ext4`, `btrfs` |
| `storage.protection` | status, preflight, execute, verify, recover, **protection state**; declares which operations need the lock and which apps must pause | `snapraid` first; later `replication`, `backup` (restic, already `requires = ["storage"]`) |
| `storage.access` | export a dataset, permissions mapping, reload, health | `samba` (exists as a capability), `nfs` |

Consequences to keep honest:

- **SnapRAID needs the pool seam first.** Its pieces in core today: mergerfs view, parity timers, the removal limits, `sync -E`, member-by-label mount.
  The first step is to give core a pool-with-members record and a protection hook, then move the SnapRAID code out behind it, with the
  characterization tests above as the safety net. Moving it before that would only relocate the coupling.
- **ZFS is an addon like the others (`storage-zfs`), and nothing is on by default.** `role = "minimal"` has no storage at all. `role = "homeserver"`
  still *names* `storage`, `storage-zfs`, `incus`, `samba`, `backup` (it is a preset of capabilities, as today), so an existing server keeps its
  behaviour. Incus uses a ZFS pool for container storage today, so `incus` needs a filesystem addon or falls back to `dir`
  (`incusDefaultPool = "dir"` exists): make that a declared `needs`, not an assumption.
- **"Off costs nothing" is already the capability rule** (PLAN-modular-core): a server without SnapRAID gets no mergerfs, no snapraid binary, no
  parity timers. This is where the bloat reduction is real, and it is testable with `scripts/dev/nix-matrix.sh`.
- **A dataset can only ask for what a provider says it can do.** A dataset on a filesystem without snapshots offers none; the web hides the action.
- **Cost:** a contract that three kinds of addon share is the hard part, and a contract drawn from one implementation (today ZFS and SnapRAID) is
  usually wrong for the third. Write it against four cases on paper first (zfs, xfs-in-snapraid, nfs export, restic).

## Proposal

### 0.15 (no features, ADR 0035)

1. **Diagnose the failing sync** (bug work): collect the refusal records of the last runs from the server (job records, `hs sync` output), say per run
   which rule stopped it and what moved the files. Output: a note and, if the cause is a bug, a fix. Limits are not raised to get green.
2. **Characterization tests of the SnapRAID safety rules** before the P7 port (missing member, not-mounted member, limit per share, zero-size,
   paused, locked), as ADR 0035 and issue #1444 already require.
3. **Domain-model ADR** (storage): Pool, Dataset, Location, the three addon slots, Operation; maps today's `pools` table, `kind`, `role` and the share
   onto them without changing behaviour. It draws the core/addon line and the contracts of "The split". The Rust port of P7 is written against these types (typed errors, a trait for the system as CODE-PRACTICES
   demands), so later features are additions, not a second rewrite.
4. **ADRs, text only:** provider and protection contract, maintenance operation and journal, dataset and placement, export model (SMB now, NFS
   later), app storage requirements, federation. Each states what is *not* decided and what 0.15 must leave room for.

### After 0.15 (order; milestones are the owner's choice)

| Order | Piece | Needs |
| --- | --- | --- |
| A | Configurable pool names finished (#459 steps 3 to 7, #1677); then pool `roles` beyond data/apps | domain ADR |
| A2 | Core extension points (`storage.filesystem`, `.protection`, `.access`): contract, loader, `nix-matrix` cases; `samba` and `backup` declare the slot they fill | domain ADR, A |
| A3 | Move SnapRAID out behind `storage.protection` (mergerfs, parity timers, limits); a server without it builds without those packages | A2, characterization tests, hardware run |
| B | SnapRAID preflight classification and reasons (expected, suspicious, uncertain, critical), empty-mount check, change-driven plus maximum-interval schedule; app quiesce before sync via the existing incident pause | diagnosis, characterization tests, hardware run |
| C | Operation journal: ordered steps, last completed step, `recovery-required`, no blind restart; first user is pool replace/remove and disk move | job records in Rust, P7 |
| D | Protection state per share and pool (available, staged, pending, protected, degraded) shown in web and `sys` rows (new rows only) | B, C |
| E | Dataset object over share: placement tiers (staging, primary, replica), exports as child objects; share stays the user word | A, domain ADR |
| F | App storage requirements in the recipe manifest, bound at install time; lifecycle hooks (quiesce, resume) | E, read of hobnix/recipes, Package-API |
| G | `nfs` addon in the `storage.access` slot, next to `samba` | A2, E |
| H | Federation: read-write remote dataset, then multiple locations per dataset | G, #203, #421, authorization ADR |
| I | Advisor | D, history.db |

## Questions for the owner

| Id | Question | Recommended |
| --- | --- | --- |
| S1 | ~~SnapRAID: extension or layout?~~ **Answered: addon, as a capability `storage-<thing>`; no fourth package kind; ZFS is one too; nothing on by default; they live in hobnix/official once the contract is proven.** Left: naming (`storage-snapraid`) and whether `incus` declares a `needs` on a filesystem addon | Names as given; yes, declare it |
| S2 | Keep the upload cache as the only write-back path and show its state? | Yes |
| S3 | Does the dataset replace "share" in the user interface, or stay an internal object? | Internal first; the share word stays |
| S4 | NFS before or after a read-write federation? | NFS as a plain export first (E, G), federation after |
| S5 | Milestone for A to I: one "Storage model" milestone after 0.16, or into 0.7 / 0.19? | New milestone; federation parts into 0.19 |
| S6 | May the ADRs and the P7 shaping start now, in parallel to the 0.15 port? | Yes, text and types only |

## Not verified

The SnapRAID version in nixpkgs and whether it has native snapshots; whether a failed interrupted sync is recoverable by today's scripts; what
hobnix/recipes declare for storage; the failing runs of the owner's server; whether scrub coverage is shown. No test was run.

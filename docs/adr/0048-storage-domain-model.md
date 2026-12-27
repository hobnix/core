# 0048: Storage domain model and the core/addon line

Status: Accepted (2026-12-16) by the owner with the recommended answer to each conflict: K1 (a), K2 (a), K3 (a), K4 as written, K5 (a). The conflicts table below keeps the options. Precondition of K2: the check that `provides` is valid on a `kind = "feature"` capability and what the loader does with `needs` (AC0 in record 0049, DP0 in record 0050). Nothing is built, run or tested on hardware yet. Not tested on hardware yet.
Issue: hobnix/core#1728 (epic #1725, milestone "Storage model"). Related: docs/PLAN-storage-capability.md (the plan this record follows), ADR 0002, 0008, 0009,
0035 (items 1, 4 and 5), 0036 (SA1 to SA8), 0038 (JR6, JR10), 0046, docs/PLAN-core-daemon.md (step P7, #1444), docs/PLAN-portable-install.md (#459, #1677).
Next records: 0049 (addon contracts and the operation journal), 0050 (datasets, placement, app requirements), 0051 (federation and authorization).

This record changes **no behaviour**. It names the objects the Rust port of P7 is written against, draws the line between what the core keeps and what
becomes an addon, and maps today's pools, kinds, roles and shares onto both. Where it collides with an accepted record it says so in "Conflicts" and does
not decide it: the owner does.

## Context
What is true today (read on `develop`, 2026-12-15; nothing was run):

- **The owner's direction (2026-12-15), taken as given:** 0.15 is the Rust release with no new product feature (ADR 0035 items 1, 4, 11); storage is step P7,
  last, and the owner agrees every storage change before it is built. Storage is a small core capability. Technology is addons named `storage-<thing>`
  (`storage-zfs`, `storage-xfs`, `storage-snapraid`, `storage-nfs`) in three slots: `storage.filesystem`, `storage.protection`, `storage.access`. There is no
  fourth package kind. Nothing is on by default; `role = "minimal"` has no storage; `role = "homeserver"` still names the whole set so that existing servers do
  not change. Addons stay in core's `capabilities/` until the contract is proven, then move to hobnix/official.
- **One block.** `capabilities/storage` (manifest: `kind = "feature"`, `requires = []`, `provides = []`, `needs = []`) holds ZFS, SnapRAID, mergerfs, LUKS and
  the share code; its `tools` list names `zpool`, `zfs`, `snapraid`, `mergerfs`, `cryptsetup`, `btrfs`, `xfs_admin`. `samba`, `backup` and `incus` are their own
  capabilities with `requires = ["storage"]`. Every shipped manifest has `needs = []`; that `pkg.py` carries the field (`CAP_LISTS`) is all that was read of
  it. Whether the loader acts on `needs` anywhere: **not checked.**
- **Pools.** The table is `pools = { name = { role = "data"|"apps", kind = "zfs"|"snapraid" } }` in `machine.toml` (`config/schema.toml` key `pools`; read by
  `scripts/lib/pools.sh`, written by `scripts/lib/pools-write.sh`). Without a `pools` line the legacy rows apply: `bulk` (role data, kind from `bulkType`) and
  `fast` (role apps, zfs). `pools = {}` means no pool. The name rule is `^[a-z][a-z0-9]{0,11}$` (`pool_name_ok`). Names are only half configurable: 99 files
  still name `bulk` and `fast` (`tests/pool-names-ratchet.tsv`, #1677, epic #459).
- **Disks and members.** SnapRAID members are plain disks with labels `bulk-data-NN` and `bulk-parity-N`, mounted by `scripts/bulk-mount.sh` at
  `scripts/lib/bulkpath.sh` (`disk_dir <member>`, `disks_root`); mergerfs shows them as the view `/bulk`; the real disks are at `/mnt/bulk/pool`. A disk labelled
  `backup` is never a pool member. ZFS pools are imported by NixOS.
- **Shares.** A share is one ZFS dataset or folder: `bulk/shares/<name>`, `bulk/sensitive/<name>`, `fast/<kind>/<name>` (paths through `scripts/lib/sharepath.sh`).
  Samba exports it; the dataset and the export are one object for the user. The upload cache (snapraid layout only, `hs share cache`, `scripts/cache-mover.sh`) is
  a **write-back cache**: writes land on a ZFS dataset on the SSD and a mover copies them to the pool later.
- **The lock.** `/run/hs-bulk.lock` (sync, scrub, cache mover, share rename, pool replace and remove). In Rust it is `locks::LockKey::Storage`, the first key in
  the order of ADR 0038 JR10, with the holder note and `PoolChange` marker (`rust/hobnix-core/src/locks.rs`).
- **The Rust core.** Operations are `ops::Operation` with a `Declaration` and, for changes, a plan and a start (ADR 0036 OP1 to OP15). The system is reached
  through one `Host` with one boxed trait per system (`Systemd`, `Kernel`, `Scripts`, `Incus`, `Lookups`, `Machine`, `Parts`, `Git`, `Shells`, `Journal`), each with a
  fake (SA1 to SA4). Errors are `Error::{Refused, Missing, Failed}`. There is no storage adapter yet: `Scripts` runs the bash commands.
- **Not verified, and not asserted here:** the SnapRAID version in nixpkgs and whether it has native snapshots; whether an interrupted `snapraid sync` is
  recoverable by today's scripts; what recipes in hobnix/recipes declare for storage (not checked: that repository is outside this session's scope; record 0050
  needs the read); whether the coverage of the last scrub is shown anywhere.

## Decision (proposed)

### The objects
1. **ST1. Five domain objects, in a module `hobnix_core::storage`.** `Disk`, `Pool`, `Dataset`, `Location` and `StorageOperation` (the last is not called
   `Operation`: `ops::Operation` exists and means a callable of the API). Each is a plain typed value; none of them runs anything. What runs is a trait (ST9).
2. **ST2. The names the P7 port uses.** These names are the contract between this record and the code; a later record may add to them, not rename them
   without a Status note.

   | Type | Is | Today's source |
   | --- | --- | --- |
   | `PoolName` | validated newtype of the name rule above (`PoolName::parse`) | `pool_name_ok`, the key of `pools` |
   | `PoolRole` | `Data` or `Apps`, `#[non_exhaustive]` | `role` of the row |
   | `AddonId` | newtype of a capability name, such as `storage-zfs` | new; the capability's `name` |
   | `Slot` | `Filesystem`, `Protection`, `Access` | new; `provides` of the addon |
   | `PoolKind` | which addons make the pool: `{ filesystem: AddonId, protection: Option<AddonId>, view: Option<ViewKind> }` | `kind = "zfs"` or `"snapraid"` (ST4) |
   | `DiskId` | stable identity of a disk (serial and WWN where there are, else the label), never `/dev/sdX` | `state.db` `disks`, labels |
   | `Disk` | `{ id, device: Option<DevicePath>, size, rotational, health: DiskHealth, label: Option<Label>, role: DiskRole }` | `storage-discover.sh`, `disk-list`, `state.db` |
   | `DiskRole` | `Free`, `Member(PoolName, MemberRole)`, `Backup`, `System`, `Foreign` | labels; `backup` is never offered as free |
   | `MemberRole` | `Data`, `Parity`, `Cache` | `bulk-data-NN`, `bulk-parity-N`, the SSD of the upload cache |
   | `Pool` | `{ name, role, kind, members: Vec<Member>, state: PoolState, root: LogicalPath }` | the `pools` row plus what is found |
   | `PoolState` | `Absent`, `Offline`, `Locked`, `Online { degraded: bool }` | `pool-state.sh`, `/run/hs/storage-locked` |
   | `DatasetId` | `{ node: NodeRef, pool: PoolName, path: DatasetPath }`; `node` is `Local` for every dataset today (record 0051 gives it remote values) | `bulk/shares/<name>` |
   | `Dataset` | `{ id, kind: DatasetKind, locations: Vec<Location>, protection: Vec<ProtectionReport>, exports: Vec<ExportRef> }` | one share (ST5) |
   | `DatasetKind` | `Share { area }`, `Volume`; `Area` is `Shares`, `Sensitive`, `Fast(kind)` | the three trees of `sharepath.sh`; Incus volumes are not modelled yet |
   | `NodeRef` | `Local` or a node of the registry (`hs node`) | ADR 0013 |
   | `Location` | `{ pool, node: NodeRef, physical: PhysicalPath, logical: LogicalPath, tier: Tier, state: LocationState }` | see ST6 |
   | `Tier` | `Staging`, `Primary`, `Replica` | the upload cache is `Staging`; today's data is `Primary`; `Replica` is new |
   | `LogicalPath` / `PhysicalPath` | newtypes; the first is what people and apps use (`/bulk/...`), the second is where bytes are (`/mnt/bulk/pool/...`) | `bulkpath.sh`, `sharepath.sh` |
   | `ProtectionState` | `Available`, `Staged`, `Pending`, `Protected`, `Degraded` | new as one model; today per mechanism (`backup --state`, `share-parity.sh`) |
   | `ProtectionReport` | `{ addon: AddonId, state: ProtectionState, last_ok, detail }`, one per protection addon that covers the dataset; the core shows the list and the worst state, and stores no total | found on paper in record 0049: SnapRAID and restic cover one share at once, so one value per dataset is wrong |
   | `Capabilities` | flags a filesystem addon states about itself, each `Yes`, `No` or `Unknown`: snapshots, quotas, checksums, redundancy, online resize, encryption, `id_shift` (container mounts with the shift), `hardlinks_within_dataset` (records 0049 and 0050) | new; today `if kind == ...` |
   | `StorageOperation` | `{ id, kind: OpKind, pool: PoolName, steps: Vec<StepRecord>, state: OpState, job: JobId }` (record 0049) | none; today only the job record |
   | `StorageError` | typed reasons (`NotMounted`, `LockBusy`, `LimitExceeded`, `NeedsRecovery`, `NotSupported`, ...) that map to `Error::{Refused, Missing, Failed}` and to codes in `error-codes.tsv` (ADR 0028) | the refusals in `bulk-sync.sh`, `manage-pool.sh` |

   `Dataset.protection` and `Location.state` are read-only values computed from facts; nothing stores `Protected`. `Available` (no addon covers it) and `Staged` (a `Staging` location holds data not yet on the primary) are made by the core from the locations; the others are reported by a protection addon.
3. **ST3. Stable identity.** A `Disk` is found by `DiskId`, never by device name; a `Dataset` by `DatasetId`, never by a path string; a path crosses the module
   boundary only as `LogicalPath` or `PhysicalPath`. Both come from one function each (the Rust form of `bulkpath.sh` and `sharepath.sh`): no literal
   `/mnt/bulk/...` or `/bulk` in new code (the rule of `tests/bulkpath.sh` stays).

### The map from today (no change of behaviour)
4. **ST4. `kind` stays in `machine.toml` as it is.** `zfs` and `snapraid` are not renamed and the `pools` line is not rewritten. In the core a kind is read into a
   `PoolKind`:

   | `kind` | filesystem addon | protection addon | view | members |
   | --- | --- | --- | --- | --- |
   | `zfs` | `storage-zfs` | none (redundancy is a property of the vdevs, so a `Capabilities` flag) | none | vdevs of the zpool |
   | `snapraid` | `storage-xfs` or `storage-ext4` per member disk (adoption also accepts btrfs; which file system a member has is read, not assumed) | `storage-snapraid` | mergerfs at `/bulk` | `bulk-data-NN`, `bulk-parity-N` |

   Whether `ext4`, `btrfs` and `xfs` are three addons or one is open (below). Today's pool names `bulk` and `fast` and the legacy rows are `Pool` values read from
   the same function; finishing #1677 (code that no longer names `bulk` and `fast`) is **not** part of this record and not a precondition of the port: the port
   takes names from `Pool`, it does not copy the 99 files.
5. **ST5. A share is a dataset plus an export, and stays the word of the user.** `Dataset` is the internal object; the `sys` rows, the web pages and `hs share`
   keep saying share (owner direction; plan question S3, recommended "internal first"). Samba is the first `storage.access` addon; the export of a share is the
   Samba share that `sync-shares.sh` registers. Placement tiers, replicas and exports as child objects are record 0050 and add no field to this one.
6. **ST6. Locations.** Every dataset has one `Primary` location on a local pool. The upload cache is a second location of the same dataset with tier `Staging`
   (a ZFS dataset on the SSD, `cache-mover.sh` moves it), and **it stays**: it is a write-back cache, the only one, and it is shown as the protection state
   `Staged` ("on the SSD, not yet on the pool"), not removed and not hidden. A remote read-only mount of another server's share (`hs remote`) is a `Location`
   with `node` not local, `Replica` is not used for it; record 0051 owns it.
7. **ST7. The lock.** Storage stays one lock, `LockKey::Storage`. The domain adds none. Which operations take it is declared per operation (ADR 0036 OP3, OP5)
   as today; the protection addon declares which of its operations need it (record 0049).

### What the core keeps and what leaves
8. **ST8. The core `storage` capability keeps:** discovery and identity of disks, SMART and health, the `pools` rows and the dataset records, the storage lock
   and its holder note, the operation journal (record 0049), the protection state, the storage events (`storage.*` kinds in `event-kinds.tsv`), the `sys`
   rows and web pages, the contracts of the three slots, the encryption and unlock path (`crypt.sh`, `unlock.sh`: boot and recovery stay bash, ADR 0001), and
   `bulk-mount.sh` (the boot path stays bash, migration map). The core does **not** know ZFS, SnapRAID, mergerfs or Samba by name.

   | Leaves for an addon | Addon (slot) | What goes with it |
   | --- | --- | --- |
   | ZFS pool, dataset, snapshot, scrub, ZED hook | `storage-zfs` (filesystem) | `zpool`, `zfs`, the ZFS options of `module.nix` |
   | XFS, ext4, btrfs members: format, label, mount, resize | `storage-xfs`, others (filesystem) | `mkfs.*`, `xfs_admin`, `btrfs` |
   | SnapRAID sync, scrub, limits, `sync -E`, parity timers; mergerfs view | `storage-snapraid` (protection, plus the view) | `snapraid`, `mergerfs`, `hs-bulk-sync` and `hs-bulk-scrub` units |
   | Samba share and permission mapping | `samba` (access; the name stays) | `samba-tool`, `sharesec`, ACL code |
   | NFS export | `storage-nfs` (access) | new; exists nowhere in the tree |
   | restic to the `backup` disk | `backup` (protection) | already its own capability |

   Naming: `storage-<thing>`. `samba` and `backup` keep their names (renaming accepted capabilities buys nothing); they declare the slot they fill.
9. **ST9. The port is written to traits, in the shape of ADR 0036.** Each slot is a trait in `hobnix_core::storage` with methods in domain words that return the
   types of ST2 (`FilesystemAddon`, `ProtectionAddon`, `AccessAddon`; their methods are record 0049), held by `Host` as one more boxed system and with a fake in
   `system::fake` (SA2, SA3). A reading method is documented as a read and a changing method as a change (SA4). Blocking, no Tokio in `hobnix-core` (SA5). The
   disk side (`lsblk`, `udev`, SMART) is a trait `Disks` of its own (SA2): discovery does not belong to a filesystem addon.
10. **ST10. The addon is its capability plus its implementation.** For 0.15 the implementation of an addon is code in `hobnix-core`, selected at run time by the
    pool's `PoolKind` and compiled in for every server. What is optional is the capability: a server without `storage-snapraid` gets no `snapraid`, no `mergerfs`,
    no parity timers (testable with `scripts/dev/nix-matrix.sh`), and the implementation reports `StorageError::NotInstalled` if a pool names it. Whether an
    implementation can later live outside the core (ADR 0031 `[[binary]]`, ADR 0010 JSON lines) is a question of record 0049 and is not decided here.
11. **ST11. Roles and defaults.** `role = "minimal"` names no storage capability. `role = "homeserver"` names `storage`, `storage-zfs`, `storage-snapraid`, `storage-xfs`,
    `storage-ext4`, `incus`, `samba`, `backup`, so that an existing server evaluates as before; whether `storage-snapraid` and `storage-xfs` are named for a
    server whose `pools` has no snapraid row is not changed by this record (it keeps today's set). No addon is on unless a role or the owner names it.
12. **ST12. `incus` declares a need.** `incus` declares `needs = ["storage.filesystem"]` (it uses a pool of a filesystem addon for container storage). The fallback is
    the Incus `dir` pool, which exists today as `incusDefaultPool = "dir"` and stays the answer when no filesystem addon is on. Today `incus` is `requires = ["storage"]`;
    the change of manifest is built with the addon split, not here. Because every shipped `needs` is empty and the loader's use of `needs` is not checked, this rule
    first needs a check of what the loader does with it (open points).
13. **ST13. Where the addons live.** They are written in `capabilities/` of this repository and move to hobnix/official when the contract is proven (record 0049
    names the test), as the owner directed. Which repository is named: ADR 0017 says hobnix/capabilities, docs/PLAN-packages.md says hobnix/official; not decided here.

### What this record leaves room for (0.15)
14. **ST14. Nothing here is built in 0.15 beyond the port.** The port may create the types of ST2 and read today's data into them (a read-only `Pool` and `Disk`
    list is the likely first use); it adds no operation that does not exist today, no journal, no `Staged` or `Pending` display, no NFS and no replica. Each of those
    is a feature after 0.15 (plan order A to I). The order stays as the plan says: the port first, characterization tests first (#1444), the owner agrees each
    storage change.
15. **ST15. Records of state.** A `Pool` is declarative (the `machine.toml` row, ADR 0002 `store = "machine"`, written through the `Machine` adapter of ADR 0046). A
    `Disk` is runtime state in `state.db` as today. Dataset records beyond what the file systems already say (placement, protection policy, exports) are runtime
    state too and are decided in record 0050; **until then a `Dataset` is derived from the pool, the tree and the Samba registry and is never stored.**

## Conflicts with accepted records and rules
None of these is decided here. Each needs an answer from the owner before this record is accepted.

| # | Collision | Options | Recommendation |
| --- | --- | --- | --- |
| K1 | ADR 0008 rule 3 lists storage, samba and incus as what "the core keeps to run at all"; ADR 0009 keeps "a short list" in the core. Moving filesystem, protection and access technology into addons, and `role = "minimal"` having no storage, narrows that list. | (a) Read "storage" in rule 3 as the small core capability of ST8 and add a Status note to 0008 and 0009 that technology addons are capabilities outside the short list. (b) Supersede rule 3. | (a): a Status note, no rewrite (records are never rewritten). `samba` and `incus` are already moving to hobnix/official in PLAN-packages; that move needs its own record, not this one. |
| K2 | ADR 0008 rule 2 and PLAN-modular-core: a `kind = "provider"` capability has one active variant ("one variant is active per provider capability"). A server needs `storage-zfs` and `storage-snapraid` (and later `storage-nfs` and `samba`) **on at once**. The plan says addons are `kind = "provider"`. | (a) Addons are `kind = "feature"` capabilities that `provide` a slot; a slot may have many active providers and a pool picks one by `PoolKind`. (b) Give the three slots rules of their own in 0008. (c) One provider capability per slot with variants (cannot hold zfs and xfs together). | (a). It needs no loader change if `provides` is allowed on a feature capability (not checked). The word "provider" is then not used for storage addons. |
| K3 | The plan names variant scripts in `scripts/providers/<capability>/<variant>.sh` as the contract. ADR 0032 keeps bash for the launcher, installer and recovery only, and ADR 0036 SA1 makes the system layer the only way to the system. A new addon contract in bash would be new bash code outside both. | (a) Traits in the core (ST9, ST10) and no `scripts/providers` for storage. (b) A bash contract for 0.14 behaviour, ported later. | (a). The existing bash stays as it is until each group is ported (ADR 0001). |
| K4 | ADR 0035 item 4 allows no new feature in 0.15; the contracts, NFS, the journal, `Staged`/`Pending` and federation are features. | They stay design only in 0.15 (ST14). | As written. No conflict if ST14 holds; it is named so nobody builds from this record in 0.15. |
| K5 | `bulk-mount.service` has `restartIfChanged = false` (`.claude/rules/storage.md`): the mergerfs daemons live in its process group. Moving the unit into `storage-snapraid`'s module changes where it is defined, and any rename or option change restarts it and breaks `/bulk` under every container with a folder of it. | (a) Keep the unit and its flag byte for byte in the move and add a test that reads the evaluated unit. (b) Leave the unit in core. | (a), as a precondition of step A3 in the plan. Rules of the storage area are not changed by this record. |

## Consequences
- The port of P7 has types and traits to write against; a later feature is an addition (a new `AddonId`, a new `Tier`), not a second rewrite.
- Easier: a server without SnapRAID or ZFS builds without their packages; the web can hide an action a filesystem says it cannot do (`Capabilities`).
- Harder: the seam is real work. Today SnapRAID is entangled with the pool (the mergerfs view, the lock, `bulk-mount.sh` finding members by label, `sync -E` on
  removal), so moving it out needs `Pool` with members and the protection trait **before** the code leaves core; moving it first only moves the coupling.
- Follows: record 0049 (contracts, journal), 0050 (datasets, placement, app requirements), 0051 (federation); issue #1444 (P7) links to this record when it is accepted;
  #1677 stays as it is; the check of `needs` in the loader (a small read-only task).

## Open points
- Whether xfs, ext4 and btrfs are three addons or one `storage-blockfs` with a variant; the plan lists three names.
- What the loader does with `needs` and whether `provides` is valid on `kind = "feature"` (K2); one read of `scripts/pkg.py` and the capability loader answers both.
- Where a dataset record lives once it carries more than the file system says (record 0050).
- Whether Incus volumes (`hs ct <name> storage add <pool>`) are `DatasetKind::Volume` of this model or stay Incus's own; they are not in the backup today (ADR 0035 Consequences, #1408).
- The name of the repository addons move to (ST13).
- Behaviour of the SnapRAID problem on the owner's server (why scheduled syncs stop) is bug work of 0.15, not part of this record.

## Not tested on hardware yet
Nothing was run. The record rests on a read of `develop`. Every step that follows it (the types, the traits, a first read-only `Pool` list) needs a run on a real
server with a ZFS pool and a SnapRAID pool before it is called done; the owner agrees each storage change before it is built.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- xfs, ext4, btrfs: three addons or one? **Decided:** One storage-blockfs with a variant.
- Are Incus volumes datasets of this model? **Decided:** Yes, so they can be backed up; today they are not.

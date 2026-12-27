# 0049: Storage addon contracts (filesystem, protection, access) and the operation journal

Status: Accepted (2026-12-17) by the owner, as written, with the recommended answer to each open decision: J1 (a), J2 (a), J3 as in 0048, J4 as written. AC0, the loader check, was read on 2026-12-17: `provides` is accepted on a capability of either type and `needs` is a validated list of capability names that `pkg_dependents` counts like `requires` (scripts/pkg.py `capability_problems`, scripts/lib/pkg-deps.sh); no rule that one provider of a slot is active was found in scripts/, nix/ or config/, so the loader does not have to change first. Read, not run. Nothing is built or tested on hardware yet. Not tested on hardware yet.
Issue: hobnix/core#1729 (epic #1725, milestone "Storage model"). Related: ADR 0048 (the types and the slots; this record uses its names and is read with it), 0001, 0010,
0031, 0035 (items 1 and 4), 0036 (OP3, OP5, SA2 to SA8), 0038 (JR6, JR10, JR11, JR17, JR21), 0043, docs/PLAN-storage-capability.md.

This record changes no behaviour and builds nothing. It writes the three contracts of ADR 0048 and the journal of a storage operation, and checks them **on paper**
against four cases: a ZFS pool, an XFS disk inside SnapRAID, an NFS export and restic. Where a case does not fit, the gap is named, not hidden.

## Context
What is true today (read on `develop`, 2026-12-15; nothing was run):

- **No contract.** Behaviour is `if kind == ...` in `manage-pool.sh`, `bulk-sync.sh`, `bulk-mount.sh`, `share-*.sh`, `disk-*.sh`, `backup.sh`. The core has `Scripts`
  (runs a bash command) and no storage adapter (ADR 0048 Context).
- **The nearest thing to an operation journal is the job record** (ADR 0004, 0034, 0038, 0043): states, steps and progress of a job, a file while it runs. It does not
  say which step of a data move was completed, and a job that was running at a reboot ends `interrupted` and is never started again by itself (JR17).
- **Data movement and its restart today.** `disk-move.sh` copies with `rsync -aHAXR --ignore-existing --remove-source-files` and, if it stops, prints "Nothing was removed
  from <member> that is not on <to>. Start it again to go on."; that sentence is the whole recovery story, kept by the way rsync works, not by a record. `bulk-sync.sh`
  takes `/run/hs-bulk.lock`, refuses for a member that is not mounted (after the lock), a removal over the limit of a share, a zero-size file and changed disk UUIDs, and
  uses `sync -E` only for a disk removal done on purpose. **Not read:** `pool-change.sh` and `manage-pool.sh` replace and remove with `--drain`; **not verified:** whether an
  interrupted `snapraid sync` is recoverable by today's scripts; whether native SnapRAID snapshots exist in the version in use (version not checked); whether the coverage
  of the last scrub is shown anywhere.
- **Pause of writing apps** exists as `hs storage incident pause|resume` and as `autoMitigate`; it is not tied to a sync (no app is paused before a sync today).
- **Backup** is restic on a plain disk labelled `backup`, mounted only while a command needs it, password only through `scripts/lib/secret.sh`; shares are in or out by
  `backupNewShares`, `backup-on` and `backup-off`.
- **Rust:** `ops::Operation` (a callable with a declaration, `targets(&Value)` without a `Host`, a plan and a start, OP5), `locks::{LockKey, LockSet}` in the order of JR10,
  `jobs::Store` behind which job records are swapped (ADR 0043), `Error::{Refused, Missing, Failed}`, one `Host` with boxed traits and fakes (SA2, SA3).

## Decision (proposed)

### One shape for all three contracts
0. **AC0. Precondition: the loader check.** The owner decided (ADR 0048 K2) that addons are `kind = "feature"` capabilities that provide a slot. Before any code builds on that, one read of `scripts/pkg.py` and the capability loader must show that `provides` is valid on a feature capability and what the loader does with `needs` (today every shipped manifest has `needs = []`). Not checked yet. If the loader refuses either, the loader changes first, as its own small issue.
1. **AC1. Traits in the core, Rust words, typed values** (ADR 0048 ST9). `FilesystemAddon`, `ProtectionAddon`, `AccessAddon` are traits of `hobnix_core::storage`; each is held
   by `Host` as a boxed trait with a fake (SA3), is blocking (SA5), and every method is documented as a **read** or a **change** (SA4). They return the types of ADR 0048 and
   `StorageError`. This depends on the owner's answer to K3 of 0048 (traits, not bash providers); the lists below hold for either, only the carrier differs.
2. **AC2. Every change method states how it behaves when it runs again,** as a value of `Rerun` in its declaration: `Safe` (a second call after a stop gives the same end
   state, as `rsync --ignore-existing` does), `Check` (safe only after a read that proves the state; the method names that read), or `Never` (a point of no return: format,
   wipe, destroy, `sync -E`, `--remove-source-files` of the last file). The journal (AC12) and the recovery rule (AC13) depend on this value; it is tested (AC4).
3. **AC3. Capabilities are asked, never guessed.** `capabilities()` is a read of the thing itself (the pool's feature flags, the file system's own report), returns
   `Capabilities` with each flag `Yes`, `No` or `Unknown`, and the web treats `Unknown` as `No`. No code derives a flag from `kind` or a name. An optional action (snapshot,
   quota) is an optional sub-trait that the addon hands out only when its flag is `Yes` (`fn snapshots(&self) -> Option<&dyn Snapshots>`).
4. **AC4. One test suite for the contract,** run against the fake of each addon and, in the lab, against the real one: each change method is called twice, and once with a
   crash injected after each step of its journal (AC12). "The contract is proven" (ADR 0048 ST13) means: the four cases below pass this suite, and a person has seen one run of
   each on hardware (a ticked box, ADR 0035 item 9). Nothing moves to hobnix/official before that.
5. **AC5. Needs are declared once, per operation kind, and are static.** An addon declares for each operation it offers `Needs { locks: LockSet, resources: Vec<Target>, pause: PauseKind, long: bool }`.
   `locks` and `resources` use the existing `LockKey` (storage lock first, JR10) and the `Target` of OP5. They cannot depend on the system: `Operation::targets` takes only
   the input and no `Host`, so a need that must be read (which apps write to this pool) cannot be in it. That read belongs to the **plan**, which may read the system: the plan
   lists the apps to pause (`PauseKind::WritersOf` gives the rule, the plan gives the names). The storage lock is taken for everything that changes a pool, as the storage rule says.

### Filesystem (`storage.filesystem`)
6. **AC6. `FilesystemAddon`.** Reads: `discover(&Disks) -> Vec<FoundFs>` (what this addon recognises on the disks, without mounting by guess), `inspect(&FsRef) -> FsInfo`
   (members, size, used, mount state, `FsHealth`), `capabilities(&FsRef) -> Capabilities`, `health(&FsRef) -> FsHealth` (includes the addon's own scrub or check state where it has
   one), `datasets(&FsRef) -> Vec<DatasetInfo>`. Changes: `plan_create(&FsSpec) -> Plan` (a read), `create(&FsSpec)`, `mount`, `unmount`, `resize(grow or shrink)`, `destroy`,
   `create_dataset`, `destroy_dataset`. `mount` and `unmount` are `Rerun::Safe`; `create`, `destroy` and `destroy_dataset` are `Never` after their first write and need the typed name
   of ADR 0048's destructive rule (the name of the disk, not of the pool). `FsSpec.layout` is a value the addon defines and documents (`mirror`, `raidz`, a single disk), carried
   by the core as opaque data with a schema; the core does not interpret it.
7. **AC7. Disks stay outside.** Identity, SMART, hot-plug and labels are the core's `Disks` trait (ADR 0048 ST9), not an addon. A filesystem addon receives `DiskId`s and a
   `Disks` handle. The boot mount stays `bulk-mount.sh` (bash, ADR 0001): during boot the core is not asked to mount; `mount` and `unmount` are for work done while the server runs.

### Protection (`storage.protection`)
8. **AC8. `ProtectionAddon`.** Reads: `status(&Scope) -> ProtectionReport`, `preflight(&Scope, &RunKind) -> Preflight`, `verify(&Scope) -> VerifyReport`, `declares() -> ProtectionDeclaration`.
   Changes: `execute(&PreflightPass, &mut Step, &Cancel) -> Outcome`, `restore(&Scope, &RestoreSpec)` (data comes back from a copy), `recover(&StorageOperation) -> RecoveryPlan`
   (an interrupted operation is made consistent; a different thing from `restore`). `Scope` is `Pool(PoolName)` or `Datasets(Vec<DatasetId>)`: SnapRAID covers a pool, restic covers
   datasets chosen by `backupNewShares`, `backup-on` and `backup-off`.
9. **AC9. Preflight classifies and gives reasons,** it does not just pass or fail: `Preflight { verdict: Go | Hold | Refuse, findings: Vec<Finding> }`, a `Finding` is
   `{ class: Expected | Suspicious | Uncertain | Critical, reason: Reason, facts }` and the reason is shown to the person. `Refuse` is for what is unsafe whatever anyone says (a member not mounted,
   an empty mount where data was); `Hold` is what a person may override by naming it (the removal limit of a share). Today's checks of `bulk-sync.sh` are the first findings; their
   order and wording are characterised first (plan 0.15 item 2) and not changed by this record.
10. **AC10. The protection state is reported, not stored.** `status` returns `Pending` (changes since the last good run), `Protected` or `Degraded` with the time of the last good run
    (ADR 0048 `ProtectionReport`). Which apps must pause is `declares().pause` per operation kind and the plan's list (AC5); the pause and the resume are journal steps (AC12), and the
    resume runs even when the work fails or is cancelled.

### Access (`storage.access`)
11. **AC11. `AccessAddon`.** Reads: `exports() -> Vec<ExportInfo>`, `plan_mapping(&[Grant]) -> MappingPlan` (who may do what, in the protocol's words), `health() -> AccessHealth`.
    Changes: `export(&Dataset, &ExportSpec)`, `unexport(&ExportRef)`, `apply_mapping(&MappingPlan)`, `reload()`. `Grant { principal: Principal, level: Read | Write }` with
    `Principal::{User, Group, Host, Network, Node(NodeRef)}` (`Node` is a paired server with a grant; the addon turns it into an account or an address, record 0051). `reload` is `Rerun::Safe`. Samba's rule "permissions are checked when a connection opens, so test with a new connection" is part of
    what `reload` reports (`TakesEffect::{Now, NewConnections}`), not a hidden fact.

### The operation journal
12. **AC12. One journal per storage operation.** A `StorageOperation` (ADR 0048) is started as a core job (ADR 0038) and has the same id as its job record; the record says the job's
    status, the journal says the data steps. The journal is a list of `StepRecord { index, name, rerun: Rerun, state: Pending | Running | Done | Failed | Skipped, started, ended, detail }`
    and the operation state is `Planned | Running | Done | Failed | Cancelled | Interrupted | RecoveryRequired | Abandoned`. Rules: a step is written `Running` **before** its work begins and
    `Done` after it; the last completed step is the last `Done` in order; the plan (its hash) is stored with the journal so that a later start can tell whether it is the same plan. A step
    is a unit the addon names (`pause apps`, `copy folder X`, `verify copy`, `remove source`, `resume apps`); a step that moves data states what is the same on both sides when it is `Done`.
    The journal is written whole and atomically through the same layer as job records (`jobs::Store`, ADR 0038 JR1; the file today and `history.db` when ADR 0043 gets there), and is
    not kept in a shell variable or a log.
13. **AC13. No blind restart.** When the lock is gone (kernel locks end with the process, JR11) and a journal says `Running`, reconcile (`hs jobs reconcile`, at boot and by the monitor) sets it
    to `Interrupted` and then decides: if the step that was `Running` has `Rerun::Safe`, or `Check` and its check passes, the state stays `Interrupted` and a person may start the same operation again, which
    **continues from the last `Done` step** only when the plan hash matches; otherwise, or if the step was `Never`, the state is `RecoveryRequired`. While a journal of a scope is `RecoveryRequired` any
    new change of that scope is refused with `StorageError::NeedsRecovery` naming the operation. Nothing starts a storage operation again by itself (JR17).
14. **AC14. The ways out of `RecoveryRequired`** are two, both started by a person, both as a job with a plan first: `recover` (the addon's `recover` gives a `RecoveryPlan`; the person types the name of the
    disk or pool that changes) and `abandon` (nothing is undone; the journal ends `Abandoned` with the person's note, and the scope is free again). `abandon` is a destructive command in the sense of
    the project rule: plan shown, name typed, never in the same block as a reboot or wipe.
15. **AC15. Events.** `storage.op.started`, `storage.op.step`, `storage.op.done`, `storage.op.failed`, `storage.op.interrupted` and `storage.op.recovery-required` are new kinds in `event-kinds.tsv`
    (the file and its generated table are changed by the build pull request, not here), sent after the journal write (the rule of ADR 0040). `recovery-required` is a warning and goes to health as a problem
    until resolved.
16. **AC16. Scope for 0.15.** The journal is **not built in 0.15**: it is a feature (ADR 0035 items 4, 11) and plan step C. The port of P7 writes `Step` and `Rerun` into its types so that the journal is an
    addition; the first users when it is built are pool replace and remove and `disk move`.

## The four cases on paper
`yes` = fits the contract as written. A named gap has a number and is settled in the table "Gaps found".

| Case | Filesystem | Protection | Access |
| --- | --- | --- | --- |
| **ZFS pool** (`storage-zfs`) | `discover` from `zpool import`, `inspect`, `capabilities` (snapshots, quotas, checksums, redundancy: `Yes` as the pool's features say), `create` from `FsSpec.layout`, `datasets`, `create_dataset`: yes. Gaps G1, G2 | none; redundancy is a capability, not protection | via Samba (`samba` is the first access addon): yes |
| **XFS in SnapRAID** (`storage-xfs` + `storage-snapraid`) | one filesystem per member disk: `create` (mkfs, label `bulk-data-NN`), `mount` at `disk_dir`, `resize` grow only (`Capabilities` says shrink is `No`), `capabilities` `No` for snapshots, checksums, redundancy: yes. `datasets` are folders of the merged view: gap G3 | `preflight` with today's checks, `execute` sync, `verify` scrub, `recover`: yes. The merged view is no method of the three: gap G3 | Samba on the view: yes |
| **NFS export** (`storage-nfs`) | none | none | `export`, `unexport`, `reload`, `health`: yes. `Grant` needs hosts and networks (put in AC11), no users in AUTH_SYS: gap G4 |
| **restic** (`backup`) | none (the target disk is a `Disk` with role `Backup`, mounted for the run only: gap G5) | `status`, `preflight` (disk present, password readable through `secret.sh`, space), `execute`, `verify` (check, restore drill), `restore`: yes. `Scope::Datasets`, needs no storage lock because it only reads the pool: gap G5 | none |

| Gap | What the paper check found | Settled by |
| --- | --- | --- |
| G1 | `FsSpec` cannot be "a list of disks": a ZFS pool has a layout (mirror, raidz, spares) and SnapRAID has data and parity roles | `FsSpec.layout`, opaque to the core, with a schema the addon publishes (AC6) |
| G2 | The zpool is imported by NixOS at boot, not by the core; ZED events come from outside | `mount` only verifies and is `Rerun::Safe`; the ZED hook stays and starts the core operation (migration map, `disk-event` and `zed-event` rows) |
| G3 | SnapRAID presents the members as one tree (mergerfs): the **view** belongs to no slot, and a share is a folder across disks, not a dataset of a filesystem | the protection addon owns the view as part of its `declares()` (`view: true`, ADR 0048 `PoolKind.view`), the way `storage-snapraid` brings mergerfs today; `create_dataset` for such a pool is a folder in the view. Kept as it is, on purpose |
| G4 | NFS with AUTH_SYS trusts the client's address and numeric ids, there are no users; Samba grants name AD users | `Principal::{Host, Network}` and `MappingPlan` carrying numeric ids; Kerberos is **not** decided here (record 0051) |
| G5 | restic's target is a disk, not a pool, and not a lock of the pool; two runs on one backup disk must exclude each other | `Needs.resources` with a `Target` for the disk (OP5), no storage lock (AC5); whether today's `backup.sh` already has a lock of its own is **not read** |
| G6 | One share is covered by two protections (SnapRAID and restic) | `Dataset.protection` is a list of `ProtectionReport`; ADR 0048 was changed for it |
| G7 | "recover" means two things: bring back lost data (restic) and make an interrupted operation consistent | two methods, `restore` and `recover` (AC8) |

## Conflicts with accepted records and rules
None is decided here; each needs the owner.

| # | Collision | Options | Recommendation |
| --- | --- | --- | --- |
| J1 | ADR 0043 and ADR 0004 rule 8 treat `interrupted` as an ended job: its record is imported into `history.db`, its file renamed `.json.moved` and removed after a release, and retention drops it by age or count. A journal in `RecoveryRequired` must not be dropped, whatever its age: it is the only record of where a data move stopped. | (a) The journal is its own record beside the job record, with its own retention rule: kept until it is `Done`, `Cancelled` or `Abandoned`. (b) The job record of an operation with an open journal is kept by an exception to the retention. | (a). (b) is an exception, which ADR 0035 item 5 forbids; (a) is a rule about a kind of record. |
| J2 | `Operation::targets` has no `Host` (OP5), so what an addon needs at run time cannot appear in it (AC5). | (a) static needs per operation kind plus a plan that lists the apps (AC5). (b) Give `targets` a read-only `Host`. | (a): it keeps OP5 as accepted. |
| J3 | K3 of record 0048 (bash `scripts/providers/` against ADR 0032 and 0036): AC1 assumes traits. | as in 0048 | as in 0048 |
| J4 | ADR 0035 item 4: no new feature in 0.15; the contracts, the journal, preflight classes, NFS are features. | They are design only in 0.15 (AC16). | As written. |

## Consequences
- The P7 port can write one `Fs`, one `Protection`, one `Access` trait and fakes, and the characterization tests of today's safety rules become the first tests of `ProtectionAddon::preflight`.
- Every addon is judged by the same suite (AC4), which is also the entry test for hobnix/official.
- A journal makes a half-done pool change visible and refuses the next one; it also makes the project say "recovery required" where today it says "start it again" (`disk-move.sh`) and nothing for the rest.
- Harder: three traits with a shared `Needs` and `Rerun` are the part the plan called the hard one. Four cases are enough to find G1 to G7, not to prove the contract; a fifth (btrfs, a remote filesystem) would find more.
- Follows: record 0050 (placement, which says who produces `Staged`), 0051 (G4, the access side of federation); issue for the characterization tests of the safety rules; the read of `pool-change.sh` and `manage-pool.sh` `--drain` that this record did not make; an issue for the journal (plan step C).

## Open points
- Whether an implementation can live outside the core binary (ADR 0031 `[[binary]]`, ADR 0010 JSON lines) and still meet AC1 to AC4; for 0.15 they are in the core (ADR 0048 ST10).
- Whether `abandon` needs a second person or a delay; one typed name is proposed.
- The exact `StepRecord` file format and its name (`<id>.journal.json` is a guess); `Rerun` of each step of today's commands is the work of the first build.
- Whether a recovery of ZFS can be offered at all beyond `zpool` own tools; not read.
- How `Unknown` is shown in the web page; a design question for the page that shows capabilities.

## Not tested on hardware yet
Nothing was run. The four cases were checked by reading `develop`, not by running them. A step of this record is done only after a person has seen it on a real server: a ZFS pool, a SnapRAID pool with XFS
members, an NFS export and a restic run, each with a crash injected at a journal step.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- May an addon live outside the core binary? Second confirmation for abandon? **Decided:** Keep them in the core. One typed name is enough.

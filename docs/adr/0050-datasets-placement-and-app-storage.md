# 0050: Datasets, placement and what an app asks of storage

Status: Accepted (2026-12-17) by the owner, as written, with the recommended answer to each open decision: P1 (a), P2 as written, P3 no change, P4 (a); `DatasetPolicy` lives in a `state.db` table. DP0, the loader check, is the one of record 0049 AC0 (read on 2026-12-17, no change of the loader needed). hobnix/recipes is deprecated (owner, 2026-12-17): the recipes that declare storage are read in hobnix/official, not in hobnix/recipes. Nothing is built or tested on hardware yet. Not tested on hardware yet.
Issue: hobnix/core#1730 (epic #1725, milestone "Storage model"). Related: ADR 0048 (types: `Dataset`, `Location`, `Tier`, `LogicalPath`), 0049 (contracts, journal, `Needs`), 0002, 0008
(rule 4, the package API), 0035 (items 1 and 4), docs/Package-API.md, docs/PLAN-storage-capability.md.

This record changes no behaviour. It decides how the **share** (the user's word) becomes a **dataset** with placement, what a recipe may declare about its storage, and when the
core calls the app (prepare, quiesce, resume). The recipe schema is sketched against two apps: the film and series stack (arr) and Jellyfin.

## Context
What is true today (read on `develop`, 2026-12-15; nothing was run):

- **A share is a folder or ZFS dataset and its policy is scattered.** `bulk/shares/<name>`, `bulk/sensitive/<name>`, `fast/<kind>/<name>` (`scripts/lib/sharepath.sh`). The things one could call its policy
  live in different places: the Samba registry (permissions, `hs manage-shares`), `/var/lib/hs/backup-on` and `backup-off` (`backupNewShares`), the removal limit per share
  (`hs share <s> parity limit`), the upload cache (a folder or dataset on the SSD, a marker `<name>.off` while it is emptied), snapshots (ZFS only).
- **The upload cache** is a write-back cache (snapraid layout only; `hs share cache`, `scripts/cache-mover.sh`, `space:cache-backlog`). It is kept (owner direction) and shown as `staged`.
- **Paths.** `/bulk/...` is the mergerfs view, `/mnt/bulk/pool` the disks. The mergerfs options are `category.create=mfs` for the pool (`bulk-mount.sh`, the disk with the most free space gets a new file) and
  `category.create=ff` for the cache view. Writes that must reach the disks and not the cache go to `/mnt/bulk/pool` (storage rule).
- **How an app gets storage today.** A recipe script calls helpers: for the film and series apps `scripts/recipes/_media.sh` `media_storage <user>` mounts the share `media` read and write at `/media` with
  `manage-ct.sh <ct> --add-storage shares <share> /media --as <uid>:<gid>`, makes `movies`, `series`, `music` and `downloads/usenet/complete`, and **tries a hard link** between downloads and library
  (`media_link_check`): it passes, or it warns "Hard links do not work on this storage. Imports will copy every file". The header of `_media.sh` names radarr, sonarr, lidarr, bazarr, sabnzbd and seerr;
  **which of them call `media_storage` was not checked one by one.** The comment says why the layout is fixed: radarr, sonarr and sabnzbd "must see the share at the SAME path: a download is imported
  by a hard link, which only works inside one share and one filesystem". On snapraid a container gets the folder with `raw.idmap` (mergerfs has no `shift=true`); on ZFS with the shift.
  Inside the docker container one mapped user `media` serves every media app (`media_storage_docker`).
- **What the manifest says.** docs/Package-API.md has `[app.backup]` (`mode`, `paths`, `dump`), `[app.remove]` (`keeps`, `data`), `[app.uses]` (`ram_mb`, `disk_gb`, `ports`, `gpu`); the Marketplace compares
  `disk_gb` with the free space of the pool where a new container's disk goes (`hs sys pkg fit`). Nothing says "this app needs a share, read-only, on a fast disk".
- **Not checked:** what recipes in hobnix/recipes declare for storage; that repository is not in this session's scope, so the Jellyfin recipe itself was **not read**. What is known of Jellyfin is only the
  storage rule's sentence that it mounts `/media` from a bulk folder. The sketch for Jellyfin below is therefore a proposal, not a description.
- **The incident pause** (`hs storage incident pause|resume`, `scripts/storage-incident.sh`, `autoMitigate`) freezes the apps that write to an affected share and keeps a list in `/var/lib/hs/incident-paused`.
  Nothing pauses apps before a sync today.

## Decision (proposed)

### Dataset and share
0. **DP0. Precondition: the loader check.** `incus` and the apps' storage needs rest on `needs` and on addons that `provide` a slot as `kind = "feature"` capabilities (owner decision on ADR 0048 K2). One read of `scripts/pkg.py` and the capability loader must first show that `provides` is valid on a feature and what the loader does with `needs` (every shipped manifest has `needs = []`). Not checked yet; see ADR 0049 AC0.
1. **DP1. The share is the word of the user; `Dataset` is the object of the core** (ADR 0048 ST5, plan question S3). The `sys` rows, the web pages and `hs share` keep their words and shapes. The web may say "dataset"
   only on a page that is new, and not before the owner agrees.
2. **DP2. A dataset has one `DatasetPolicy`, a small record, and the policy moves from the scattered files into it in steps, reads first.** The fields are what exists today: `backup: On | Off`, `parity_limit`,
   `staging: On | Off`, `snapshots: Auto | Off` (where `Capabilities` says `Yes`), `placement` (DP4). A dataset's **existence** stays derived from the pools, the trees and the Samba registry; only the policy is
   stored. Where it is stored is an open point (below); the recommendation is a table in `state.db` (runtime state, ADR 0002), because policy changes take effect at once and need no rebuild. Step 1 reads the
   old places and prints the same output as today (no change of shape); step 2 writes the record and the old files become copies; step 3 removes them (ADR 0035 item 10 gives the box that must be ticked first).
3. **DP3. Exports are child objects.** `ExportRef` names an `AccessAddon` and a spec; a dataset has zero or more (`samba` today, `storage-nfs` later). The Samba share that `sync-shares.sh` registers is the first export
   and is **derived** at first: nothing new is stored for a server that has only Samba. The permissions of an export belong to the export (access addon), not to the dataset.

### Placement
4. **DP4. Placement is a policy of selectors, not of paths.** `Placement { primary: Selector, staging: Option<Selector>, replicas: Vec<Selector> }` and `Selector` is `Pool(PoolName)`, `Role(PoolRole)`
   or `Wants(Capabilities)` (a pool whose capabilities say yes). Today's choices are two: a share on the data pool (`Role(Data)`) or `hs share add --fast` (`Role(Apps)`, `Fast(kind)`); the
   upload cache is `staging`. `replicas` stays empty until a replication addon exists (plan step H); it is in the type so that the type does not change then. The core picks the pool and the addon
   makes it; if no pool matches, the operation is refused with the reason, it never falls back to another tier silently.
5. **DP5. Tiers.** `Primary` is where the data is kept and where protection is judged. `Staging` is a write-back copy that is not the keeper: data on it is **`Staged`** (ADR 0048), is moved to the primary by a
   journalled operation (ADR 0049 AC12) under the storage lock, and is shown as `staged` ("on the SSD, not yet on the pool") wherever the protection state is shown. `Replica` is a further copy that someone keeps
   (another pool, another server: record 0051). **There is no second write-back cache.** A protection addon that wants staging says so in its declaration (`staging: true`, as `storage-snapraid` does); the
   mover is that addon's operation `flush staging`, a list of `Rerun::Safe` steps.
6. **DP6. Two paths, always both named.** A `Dataset` gives a `LogicalPath` (what people and apps use; a write may land in staging) and a `PhysicalPath` per location (where bytes are; "must reach the disks" is a
   write to the primary's physical path). The storage rule "anything that must reach the disks and not the upload cache writes to `/mnt/bulk/pool`" becomes: such code asks the dataset for its primary physical path. No code
   builds either path from a string (ADR 0048 ST3).
7. **DP7. The logical path is stable.** It does not change when disks are replaced, removed, added or moved (`hs disk <m> move`, `pool replace|remove`), and apps are bound by `DatasetId`, resolved to the logical path at
   start. A physical path is never written into an app's configuration or an Incus device. Whether a dataset may move **between pools** at all (and so change its logical path, which today starts with the pool name)
   is not checked and not decided; until it is, a move between pools is not offered.

### Locality
8. **DP8. A requirement of locality is declared, not discovered by a test at install time.** `Locality` is `Any`, `Local` (on this server, on a disk the server owns: databases, caches) or `SameFilesystem(group)`:
   datasets or folders in one `group` must be on one filesystem so that a hard link between them works (the film and series stack). A pool says whether it can promise it: `Capabilities.hardlinks_within_dataset`
   is `Yes` for a ZFS dataset, **`Unknown`** for the mergerfs view, because with `category.create=mfs` a new file may land on any member and **whether `link` works across members was not verified here**;
   today's `media_link_check` finds out after the fact and only warns. With the declared form the install can say "this storage cannot promise hard links" before it mounts anything. The test of the link stays as the check of the promise.
9. **DP9. The id mapping is chosen by the core, not by the recipe.** A recipe says which user inside the instance owns the files (`user = "radarr"`); the core picks `raw.idmap` or the shift from the pool (mergerfs: no
   shift) and, on a shared dataset, one mapped user per instance as `media_storage_docker` does today. For that `Capabilities` gets a flag `id_shift` (ADR 0048 lists the flags; this record adds the name).

### What a recipe declares
10. **DP10. A new optional table in the package manifest, `[[app.storage]]`, one entry per thing the app needs.** It is additive to the package API (docs/Package-API.md), so it is not a removal and needs no deprecation
    level; it does need a new `api-level` and `requires_core` for a recipe that uses it (ADR 0008 rule 4), and the Marketplace fit check reads it. Fields:

    | Field | Values | Meaning |
    | --- | --- | --- |
    | `name` | word | the key the recipe's own text and compose file use |
    | `kind` | `dataset` (a share of the person, may be shared with other apps) or `volume` (private to the instance) | |
    | `dataset` | share name; default is `name` | which dataset; the person may pick another at install (the share picker of #1148) |
    | `mount` | absolute path inside the instance | where it appears |
    | `access` | `ro` or `rw` | |
    | `user` | name inside the instance | owner mapping (DP9) |
    | `tier` | `primary` or `fast` | placement hint (DP4) |
    | `locality` | `any`, `local`, `same-filesystem:<group>` | DP8 |
    | `protect` | `inherit` (default), `backup`, `none` | what the app expects; `none` is a statement that the data can be made again (a cache) |
    | `size_gb` | number | a hint for the fit check, as `[app.uses] disk_gb` |
    | `paths` | list of paths made at prepare | what `media_storage` makes by `mkdir` today |

    A recipe that has no `[[app.storage]]` works as today (the scripts call the helpers). While both exist the table wins and the helper calls the same core operation (one level of overlap, ADR 0008 rule 4).
11. **DP11. Sketch: the film and series stack.** Based on `_media.sh`; the list of apps is the header's and **not checked per app**.
    ```toml
    # radarr, sonarr, lidarr, sabnzbd (rw); bazarr writes subtitles next to the films (rw, not checked)
    [[app.storage]]
    name = "media"
    kind = "dataset"
    dataset = "media"
    mount = "/media"                       # the same path in every app of the stack, so that a download can be linked
    access = "rw"
    user = "radarr"                        # sonarr in sonarr's recipe, and so on
    locality = ["same-filesystem:media"]   # downloads and library in one group
    protect = "backup"
    paths = ["movies", "series", "music", "downloads/usenet/complete"]
    ```
    What this replaces: the `--add-storage ... --as <ids>` call, the `mkdir` line and the warning of `media_link_check`. What it does not replace: the write test and the link test, which become the `prepare` hook's check (DP13). A recipe
    that needs no media files (seerr is a request page; **not checked**) has no entry.
12. **DP12. Sketch: Jellyfin (a proposal, the recipe was not read).**
    ```toml
    [[app.storage]]
    name = "media"
    kind = "dataset"
    dataset = "media"                      # the same dataset as the stack, so the library is not copied
    mount = "/media"
    access = "ro"                          # a person may allow rw if the app writes metadata next to the files; not checked
    protect = "inherit"

    [[app.storage]]
    name = "state"
    kind = "volume"
    mount = "/var/lib/jellyfin"            # the path inside the instance is the recipe's; not checked
    tier = "fast"                          # the apps pool, not the parity pool
    locality = "local"
    protect = "backup"                     # the database and settings, not the transcodes
    ```
    The cache of transcodes would be a third entry with `protect = "none"`. Two things the sketch shows: a dataset shared by two kinds of app (arr writes, Jellyfin reads) is the normal case, so `kind = "dataset"` is not
    owned by one recipe and `hs remove` of one app never removes it (`[app.remove] keeps` says so in plain English today); and `volume` gives a hook for the missing piece of #1408 (a volume attached with
    `hs ct <name> storage add <pool>` is not in the backup today): a `volume` entry **is** a backup source by `protect`.

### Hooks
13. **DP13. Three hooks, optional, each a command inside the instance given as a list of words (no shell string, as `[app.version] exec`).** `prepare` runs once when the dataset is bound (folders, owner, the write and hard-link
    test), is `Rerun::Safe`, and its failure refuses the install with the reason. `quiesce` runs before a protection run whose `Needs.pause` (ADR 0049 AC5) names the app, and makes the files consistent (a dump, a flush); `resume` runs after,
    **always**, also when the run failed or was cancelled (ADR 0049 AC10). Without a `quiesce` hook the default is the existing freeze of the instance (the incident pause mechanism); an app that cannot be frozen says
    `quiesce = "none"` and the protection preflight classes the run `Uncertain` for it. Each hook has a time limit; a hook that does not end is a failed step, never a kill of the app by the storage code.
14. **DP14. Who calls what.** The protection addon's plan says which apps pause (ADR 0049 AC5), the core maps datasets to apps by the bindings of DP10 (and, for apps without the table, by their Incus devices, as the incident
    pause does today), and calls the hooks as journal steps. The recipe never calls the storage code.
15. **DP15. 0.15.** Nothing here is built in 0.15 (ADR 0035 item 4). The port may model `DatasetPolicy` and read the old places into it. `[[app.storage]]` is a package-API change: it waits for the owner's agreement and for the read of
    hobnix/recipes that this record could not make.

## Conflicts with accepted records and rules
None is decided here; each needs the owner.

| # | Collision | Options | Recommendation |
| --- | --- | --- | --- |
| P1 | ADR 0008 rule 4: `scripts/recipes/_lib.sh` is a public contract with an `api-level` that only goes up; a function is removed only after a level of warning. `media_storage` and `--add-storage` are called by recipes in hobnix/recipes. DP10 wants the manifest, not the call, to bind storage. | (a) Add the table, keep the helpers for one level, then deprecate. (b) Replace the helpers at once. | (a). (b) breaks installed recipes and the rule forbids it. |
| P2 | Plan 0.15 item 2 and ADR 0035: no feature. A dataset policy record, a manifest table and hooks are features. | They are design only in 0.15 (DP15). | As written. |
| P3 | The storage rule: shares are "one dataset/folder per share ... everyone acts as adminuser" and Samba `force user`; DP9 maps an app's user to the share owner. | None needed: DP9 keeps today's mapping (the app user is mapped 1:1 to the owner; the files stay adminuser's on disk). Named so that nobody reads DP9 as a change of owner. | No change. |
| P4 | `category.create=mfs` spreads new files over disks; DP8 asks for a promise of hard links on that view. If a link across members fails on a given setup, then either the promise is `No` for snapraid or the view needs another creation policy. | (a) Report `Unknown` and keep the link test (DP8). (b) Change the mergerfs policy to keep a folder on one disk. | (a) until a real run answers it; (b) touches storage behaviour and `restartIfChanged = false` and is a decision for the owner after a test on hardware. |

## Consequences
- The share keeps its name and its commands; the core gets one place for what is true of it. Backup on or off, parity limit and cache stop being four files.
- A recipe can say what it needs and the install can refuse before it mounts: no write path, no hard links, not enough room on the fast pool.
- The upload cache is explained instead of hidden: it is the `Staging` location, shown as `staged`.
- Harder: a manifest field, hooks and a second binding route (table and helper) for one level. A dataset shared by many apps needs a rule for who may change its policy (the person, not a recipe).
- Follows: the read of hobnix/recipes (all media recipes, Jellyfin, Immich, pelican-wings backups: the apps the storage rule names); a record for the manifest field when the owner agrees; the characterization tests of
  the scattered policy reads; plan steps E and F.

## Open points
- Where `DatasetPolicy` lives: a `state.db` table (recommended), one file per dataset in `/var/lib/hs/settings`, or `machine.toml` (declarative, rebuild). Not decided.
- Whether `Wants(Capabilities)` is needed in the first version; `Pool` and `Role` cover everything that exists today.
- Whether a dataset may move between pools (DP7).
- Whether `volume` datasets of Incus are modelled as `DatasetKind::Volume` (ADR 0048 open point) or stay Incus's.
- Whether the cache of transcodes and similar `protect = "none"` data is shown differently in the web.
- What the recipes in hobnix/official (hobnix/recipes is deprecated, owner 2026-12-17) declare today for storage, and whether any recipe has a storage need this sketch cannot say; **not checked**.

## Not tested on hardware yet
Nothing was run. The hard-link behaviour of the mergerfs view, the freeze of an app before a sync and the placement of a volume on the fast pool must each be seen on a real server before a step built on this record is called done.

## Decisions of 2026-12-27 (owner)
The owner accepted the recommendation for each open point below. A decision is not a build: nothing here is built by it.

- Where does DatasetPolicy live, and may a dataset move pools? **Decided:** A state.db table. No moving in the first version.
- Are Incus volumes datasets of this model? **Decided:** Yes, so they can be backed up; today they are not.

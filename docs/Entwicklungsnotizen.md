# Development notes

Per-feature history and implementation details moved out of CLAUDE.md so that every session does not pay for them. The text is kept verbatim, grouped by topic; CLAUDE.md has a short summary of each group and the hard rules. Read the matching section before changing that area.

## Storage

- `bulkType` in machine.toml chooses how /bulk is built (default "zfs"). With "snapraid" the
  data disks are single ext4 disks merged by mergerfs and protected by SnapRAID parity
  (sync every `syncEveryHours` = 24 by default, i.e. 03:00 nightly, scrub Sunday). No disk is listed in the config: members carry
  labels `bulk-data-NN` / `bulk-parity-N`, mounted under /mnt/bulk by scripts/bulk-mount.sh.
  Shares are plain folders there. mergerfs can't do `shift=true` mounts: shares go into
  containers with `raw.idmap` (uid 1000 / gid 100 mapped 1:1), sensitive folders are owned
  by the container's root (host id 1000000). `fast` is always ZFS.

- HDD spin-down (opt-in): `diskSpindownMinutes` in machine.toml (default 0 = off) -> `hs-disk-spindown.service` (only when > 0; at boot after bulk-mount, and again from a udev `add` rule for hot-plugged disks) runs scripts/disk-spindown.sh apply = `hdparm -S <value>` on every ROTATIONAL disk that is a bulk/parity/backup member (labels `bulk-data-NN`/`bulk-parity-N`/`backup`, or a member of the ZFS pool `bulk`); never SSD/NVMe, the system disk or `fast`. Encoding: 1..20 min = minutes*12 (5 s units), above that whole half hours 241..251 (cap 330 min = 5.5 h). `hs disk spindown status` (tsv: disk, rotational, member, state from `hdparm -C`, minutes) does not wake disks. Setting is lost on power cycle (so 0 needs nothing at boot; `apply` with 0 sends `-S 0`). Caveats: 10 to 20 s wake delay on first access; mirror disks wake one after another; some IronWolf firmware and USB bridges ignore `hdparm -S` (only a warning, no `-B` fallback); SnapRAID gains most (only the disk holding a file wakes, parity sleeps between syncs). SMART readers (disk list, monitor, smartctl exporter) use `-n standby`; the weekly/monthly self-tests and `hs disk <disk> health` deliberately wake the disk. Timers that touch the disks (sync every `syncEveryHours`, cache mover every 15 min) keep waking them: tune those too.

- `hs disk temp` mounts a disk that already has data (NTFS/exFAT/ext4...) read-only under
  /mnt/temp/<name> and publishes it as registry share `temp-<name>` (Domain Admins only, `force
  user root`); `copy` rsyncs it into /bulk/shares/<share>, `eject` removes share and mount. It
  never formats; disks with the system, ZFS/SnapRAID/RAID members or swap are not offered.
  Mounts are not persistent (stale `temp-*` shares are removed on the next call). To reuse
  the disk afterwards, wipe it with `hs manage-pool`. In the interface it is the mode "Other disk"
  of the Disks tab's edit mode (see "Disks tab" below); the tab reads `temp-disk.sh raw` (device|fs|label|bytes|mountpoints).

- Upload cache (snapraid layout only, `hs share-cache <share> on|off`): ZFS dataset
  `fast/hs-cache` (quota = cache size) at /mnt/bulk/cache. bulk-mount.sh merges the data disks
  twice (/bulk and /mnt/bulk/pool) and mounts, per cached share, a small mergerfs over
  /bulk/<kind>/<name>: cache folder first (`ff`), /mnt/bulk/pool/<kind>/<name> below. The cache
  folder existing = on; a marker `<name>.off` = being emptied (branch NC). scripts/cache-mover.sh
  moves files (untouched 10 min, not open) to /mnt/bulk/pool before every sync and when the
  cache is 80 % full; mover and sync share the lock /run/hs-bulk.lock. Anything that must reach
  the disks and not a cache writes to /mnt/bulk/pool, never /bulk. Containers see a cache only
  after a restart. The lower branch needs an explicit small minfree (`=RW,1M`), mergerfs's 4G
  default otherwise makes writes fail with "read-only file system".

- Adopting disks that already hold files (`hs manage-pool bulk --role adopt --disks ...`, e.g.
  an Unraid array): xfs/ext4/btrfs only, no LUKS/ntfs. Nothing is erased: the label
  `bulk-data-NN` is written (xfs_admin/e2label/btrfs label; xfs labels max 12 chars, which
  fits), the top-level folders move into `shares/` (rename on the same filesystem) as their own
  share `<disk>-<lowercased name>` (data-02-media; `--merge` keeps the plain name, so folders
  of the same name on several disks become one), then bulk-mount.sh merges the disk. The names are decided in
  scripts/lib/adopt-names.sh: never over 41 characters (cut, plus 6 hex digits of the sha256 of the whole name; with `--merge` a long
  share that exists keeps its name), and two folders never become one share (the plan is refused). The web interface changes a share
  that EXISTS up to 80 characters (scripts/web-serve.py SHARE_EXISTING); a new name stays at 41 (SHARE). Hidden folders and loose files stay. The disk is inspected
  with a read-only mount (`norecovery`/`noload`), so a dirty xfs log is refused with a hint.
  Tested on ext4 loop images (the sandbox kernel has no xfs driver: only the label and the
  failure path were exercised for xfs). Parity is a separate, destructive step afterwards.

- Renaming a share (`hs manage-shares <share> --rename <new>`, `R` in the Shares tab): the
  name is the folder name, so the folder is renamed on every data disk (`zfs rename` on ZFS)
  under /run/hs-bulk.lock; the Samba share is recreated with the same parameters and ACL, the
  entry in backup-off and share-sizes follows, and containers whose device source is the old
  path get the new one and restart. Refused while an upload cache is on. A manual move between
  two shares on the same disk (`mv` on the server, not via Windows) is a rename, not a copy.
  Tested with fake net/sharesec/incus on temp folders; not against real Samba/mergerfs. The
  pool is mounted with `category.create=mfs` and `minfreespace=10G`: a full disk gets no new
  files, the folder is created on whichever disk takes them.

- The bulk lock (scripts/lib/bulklock.sh, /run/hs-bulk.lock) is taken by parity sync, scrub, cache
  mover, share rename and, from the typed confirmation on, `hs manage-pool` replace/remove (hours
  of work, with a marker /run/hs-bulk.admin). A timer sync that finds a pool change running skips
  with exit 0; before this it died on SnapRAID's own lock and sent a failure alarm. The lock check
  comes before the "member not mounted" check in bulk-sync.sh, because a removal unmounts the disk.

- Confirmations in manage-pool.sh (`confirm_plan`): replace/remove/convert make you type the NAME OF THE DISK that is
  changed (`data-02`), add/adopt/create the pool name; do the same in every new destructive command. For the snapraid layout
  the questions are followed by "run the work as a background job?" (`offer_job`): the job repeats the command with
  `--yes` plus the answers (`--fs`, `--encrypt`) and takes the bulk lock itself; a passphrase travels in a 0600 file under
  /run/hs (`HS_DISK_PASSPHRASE_FILE`, read once and deleted by `crypt_get_pass`). `--yes` still takes the lock.

- Removing a SnapRAID data disk: sync once with the disk pointed at an empty folder (`sync -E`),
  only then leave it out of the config; SnapRAID refuses a config that just lacks a known disk.

- Disks for the snapraid layout are prepared with `--fs ext4|xfs|btrfs` (default ext4; asked on a terminal with
  the encryption question, see docs/COMMANDS-DESIGN.md 6c). Removing a data disk moves its files, then only records
  it in /var/lib/hs/removals: bulk-mount.sh keeps it in the SnapRAID config pointing at /var/lib/hs/removed/<name>
  and the next bulk-sync (scheduled, or started as a job when asked) runs `sync -E` and forgets it. Removal never
  runs a parity sync in the foreground. tests/pool.sh needs udev (lsblk labels), so it only runs in CI.

- `hs sync-shares` repairs ownership: a share folder not owned by adminuser (made by hand with
  sudo, or adopted from Unraid: nobody) gets all its files handed over (find + chown, files first,
  the folder last so an interrupted run repeats); `--fix-owner` does it for every share.

- `hs disk-health` (scripts/disk-health.sh, needs root): `smartctl -j -a` per disk, findings rated
  BAD (failed assessment, pending/uncorrectable sectors, last self-test failed, >=100 reallocated)
  or WATCH (reallocated, CRC errors, error log, wear, 5+ years, >=55 °C); `--list` is tab
  separated; `--test short|long` starts a self-test inside the disk, `--results` reads it. Tested
  with fake smartctl output only (no root here).
  Passed self-tests are recorded in /var/lib/hs/disk-tests (serial, hours, type, time, counters 5/187/199/error-log count) whenever `--list`, the detail or `--results` sees one; reallocated (<100), uncorrectable, CRC and error-log findings count only when they grew since the last passed test (age, heat, wear, BAD stay). A failed newest test drops the baseline.
- Daily SMART baseline (docs/PLAN-disk-health.md Part 1; `hs disk baseline`, `hs disk baseline run`, `hs sys state baseline|baseline-run`): table `baseline` in state.db, key = serial (WWN kept; a different WWN or power-on hours that went down take the baseline again, event `smart-reset`). `disk-health.sh --readings [--wake <names>]` is the only reader of the disks (`-n standby`); `state-db.py baseline-run` (timer hs-smart-baseline, 03:05) compares 5/197/198/199 and the NVMe values with the stored reading and rates healthy / watch / failing by the change since then. A level is held for 7 days, a disk unread for 6 days is woken once. Problem keys `disk:<serial>:smart-failing|smart-watch` and `smart:stale`; for a disk with a baseline row the old `disk:<serial>:worse` is suppressed. Thresholds are constants (env knobs HS_SMART_*), no machine.toml option. Tests: tests/smart-baseline.sh (part A needs jq). Not yet run on the server.

- Disk table (`monitor.sh --disks` = `hs sys monitor disks`, 12 tab separated fields, the last is the free bytes): the SMART values come from the smartctl exporter on
  this host (`metrics = true`, 127.0.0.1:9633, it scrapes every 5 minutes) when it has the disk (a current temperature), else from `smartctl -n standby` directly;
  `--fresh` asks every disk itself. The Disks tab's first reading uses the exporter (fast), every later one ([r], after a change) is `--fresh`. Roles, labels, pools,
  mounts and free space always come from lsblk, zpool and df (milliseconds). Knob HS_SMARTCTL_URL (tests use file://). Not Prometheus/Grafana: the host has no address
  on the container VLAN, and the exporter is where their data comes from.

- Hot-plugged disks (scripts/disk-event.sh, tests/disk-event.sh): a udev rule in configuration.nix (`ACTION=="add|remove"`, `DEVTYPE=="disk"`, not loop/ram/zram/sr/dm/md/nbd)
  starts `hs-disk-event@<action>-<kernel name>.service` (`hs sys disk event <action> <name>`), which describes the disk (size, model, serial, what is on it: empty, data, ZFS
  labels, array member), emits an event into the event log (disk.plugged / disk.removed; `hs disk events` shows it; the old file /var/lib/hs/disk-events is imported once and no longer written) and sends a push message; a removed pool member is high priority. It NEVER
  touches a disk: adding one stays `hs pool <pool> add` / the Disks tab. Every disk it has seen is in /var/lib/hs/disks-seen/<name> (serial|description|member): udev replays
  all add events at every boot and every `hs rebuild`, those are silent; the first run only seeds; no push message within 5 minutes after a boot (still logged). The Disks tab
  does not watch for disks: it reads when opened, `r` reloads (in the free-disk step `r` reads the free disks again). A SATA port without hot-plug support needs a SCSI rescan.

- Share sizes: ZFS datasets know theirs; on the snapraid layout `manage-shares.sh --measure`
  (nightly with hs-sync-shares, or `m` in the Shares tab) writes /var/lib/hs/share-sizes.

- manage-pool.sh also replaces and removes (`--replace <member> --disks <new>`, `--remove
  <member>`). SnapRAID members ever seen are recorded in /var/lib/snapraid/members, so a dead
  disk shows as MISSING and `hs pool bulk sync` refuses to sync (a sync would drop its files from
  parity). Disks released from a ZFS pool keep ZFS labels; the script lists them as free
  ("old ZFS label") and clears the labels before reuse.

- Testing storage code: adminuser has no sudo, so destructive paths were tested as root in
  throwaway Incus VMs with block volumes attached as disks (Debian for SnapRAID, Ubuntu
  24.04 for ZFS since it ships the zfs module). `incus launch` of a VM sometimes hangs on
  this host; run it with `timeout` and retry.

- **Maintenance window (HDD spin-down, 2026-10-12).** Everything that reads or writes the bulk,
  parity or backup HDDs runs between 03:00 and about 06:00 so the disks can sleep the rest of the day.
  Rule: no periodic job reads /bulk or /mnt/bulk outside the window; SMART polling always uses
  `smartctl -n standby` (tests/maintenance-window.sh greps for it); `df`/`zpool status|list` are fine
  (statfs and cached pool state do not wake disks), `ls`/`du`/`find` over /bulk in a timer are not
  (the cache mover's `find` runs on the SSD cache only). Schedules are the units' own `startAt`, no
  new option; `syncEveryHours` (default now 24) still controls the sync. No RandomizedDelaySec on HDD jobs.

  | Job | Schedule | Touches |
  | --- | --- | --- |
  | hs-bulk-sync (snapraid; moves the cache first) | 03:00 daily (`syncEveryHours`) | data + parity |
  | hs-smart-baseline | 03:05 daily | every disk, -n standby; a disk unread for 6 days is woken |
  | hs-selftest-short | Sat 03:10 | every disk |
  | hs-selftest-long | 03:15 daily | ONE disk per night, ordered by serial (`selftest.sh long --night`; a disk every N nights) |
  | hs-disk-erc | at boot | ZFS mirror/raidz members only: `smartctl -l scterc,70,70`; others skipped with a note |
  | hs-mac | 03:30 | SSD only (Incus) |
  | hs-sync-shares (+ measure) | 03:35 | /bulk folders |
  | hs-backup (restic) | 04:00 | bulk read, backup disk |
  | ZFS autoScrub (zfs layout) | Sun 05:00, no random delay | all pools |
  | hs-bulk-scrub (snapraid) | Sun 05:00 | data + parity |
  | hs-backup-drill | 15th 05:30 | backup disk |
  | hs-backup-drill-ct | 22nd 05:30 | backup disk |
  | hs-system-gc | Sun 06:30 | system SSD |
  | hs-cache-mover --if-full | every 15 min | `df` on the SSD cache; moves only when 80 % full |
  | hs-health-check, hs-state-collect, deck/metrics | 15 min / 1 min / 10 s / 5 min | `-n standby` SMART, `zpool status`, `df` |
  | hs-share-snapshots (opt-in `shareSnapshots`, zfs) | hourly | a snapshot is a pool write and wakes the mirrors; leave off if spin-down matters |

  atime: pools are created with `-O atime=off` (datasets inherit), ext4 data/backup disks are
  mounted `noatime` (bulk-mount.sh, backup.sh, manage-pool.sh, temp-disk.sh). Logs, state.db, metrics and
  Incus live on the system disk or `fast`, never on /bulk.

- **Never move files by hand from a pool disk into the pool (2026-10-18, data loss on a real server).** `/mnt/bulk/data-NN/shares/x/f` and
  `/bulk/shares/x/f` (or `/mnt/bulk/pool/...`) are the SAME file while the disk is a mergerfs branch, but mergerfs hands out its own inode
  numbers, so `cp`, `mv` and Midnight Commander do not see "same file": the copy opens the destination with truncate (which truncates the real
  file on the branch), reads 0 bytes, and a move then deletes the source. Reproduced with mergerfs in WSL: `cp disk/f pool/f` leaves a 0-byte file,
  `mv disk/f pool/f` loses it. A cousin emptied data-04/05/06 (about 9 TB) with mc after `hs pool bulk close` (which only sets mode NC, the disk
  stays a branch). The safe way is `hs pool bulk close <disk> --drain`: it removes the branch from the mount first (`setfattr -n
  user.mergerfs.branches -v "-$dir"`), then rsyncs into the pool. `close` now says so. Recovery: unmount the disk at once, write nothing to it,
  image it, then carve with `photorec` (tested in an Incus VM, 2026-10-19: modern XFS zeroes the extent map of a freed inode, so `xfs_undelete`
  finds nothing, on both layouts the real disks have: nrext64=0/rmapbt=0 and nrext64=1/rmapbt=1; `photorec ... fileopt,everything,disable,jpg,enable,mkv,enable,mov,enable,wholespace,search`
  got 23 of 25 carvable files back whole, the two that were written in parallel (fragmented) came back 36% and 96%; names and folders are lost,
  data without a signature (random .bin) is not carvable; `ddrescue -n` to an image file and carving from the image gave the same result; the discard
  of the LUKS mappings is off (`discard_max_bytes=0`), so fstrim cannot destroy the freed blocks; enabling every photorec type produced 24 000 junk files).

- **Recovering deleted files from a data disk (2026-10-19).** `hs disk <member> recover [--to <member>] [--types media|all]` (scripts/disk-recover.sh; web: Pool page, first-aid button
  per data disk; `hs sys disk plan|start recover <member>` and `recover-finish <member>` through disk-change.sh, allowlisted in web-serve.py). The disk leaves /bulk
  (`user.mergerfs.branches` `-dir` on /bulk and /mnt/bulk/pool, umount), the device is set read-only (`blockdev --setro`), `/var/lib/hs/recovering/<member>` makes
  bulk-mount.sh leave it alone, photorec reads the whole device and writes below `<other data disk>/shares/recovered/<member>-<date>/raw`, the result is sorted into
  videos/photos/music/documents/other and videos and music are named by their tags (ffprobe). `recover-finish` removes the marks and runs bulk-mount.sh. The job holds the
  bulk admin lock for the whole run. photorec type names are checked against 7.2 (`mp4`, `avi`, `wav`, `wmv`, `docx`, `xls`, `m4a`, `webp`, `heic` are NOT names and stop it with a
  syntax error; `mov` = mp4/mov/m4v/m4a, `riff` = avi/wav, `asf` = wmv). Tested in an Incus VM on a real XFS disk labelled bulk-data-04: 15 of 15 small files back whole, truncated and
  plain-deleted alike; tests/disk-recover.sh uses fakes. A transient unit has no terminal and photorec still runs; the script path must be absolute (the unit starts elsewhere).

- **Moving a folder from one data disk to another (2026-10-19).** `hs disk <member> move shares/<folder> [--to <member>]` (scripts/disk-move.sh; web: Pool page, arrows button per data disk
  with a folder picker; `hs sys disk plan|start move <member> --path <path> [--to <member>]`, the picker reads `hs sys disk ls <member> [--path]`). It copies from `/mnt/bulk/<from>/<path>`
  to `/mnt/bulk/<to>/<path>` (rsync -aHAXR --ignore-existing --remove-source-files), so the path in /bulk never changes and /bulk shows the same files all the time; a file the target already
  has is never overwritten (it stays and is counted); a closed disk is never a target; the job holds the bulk admin lock. This is the replacement for what people try with mc: never
  copy between a branch path and the pool. Tested in an Incus VM with mergerfs (pool md5 list identical before and after).

- **Detach and attach a data disk (2026-10-19, phase B of docs/PLAN-storage-nas.md).** `hs disk <member> detach|attach` (scripts/disk-detach.sh; web: Pool page, plug button; `hs sys disk plan|start detach|attach <member>`, detach needs the typed
  name). Detach takes the branch out of /bulk and /mnt/bulk/pool (`user.mergerfs.branches -dir`), writes the time to `/var/lib/hs/detached/<member>` and, when `detached_dir` differs from `disk_dir` (phase C), unmounts the disk and mounts it at
  `detached_dir` (refused while something has files open: the disk goes back). bulk-mount.sh mounts a detached disk at `detached_dir` and keeps it out of the merge (`mdata`) but in the SnapRAID config; bulk-sync.sh skips while any disk is
  detached; health-check.sh complains after 2 hours (`HS_DETACH_MAX`). A detached disk is not in the pool, so copying from it into /bulk is an ordinary copy: tested in an Incus VM with the exact action that destroyed files while the disk was a
  branch (the source stayed intact, the copy was complete). Attach removes the mark and runs bulk-mount.sh. Test knob HS_DETACHED_ROOT stands for the phase-C mount point.

- **The pool disks moved to /var/lib/hs/disks (2026-10-19, phase C of docs/PLAN-storage-nas.md).** `disks_root` is `/var/lib/hs/disks` (README inside), a detached disk is mounted under `/mnt/bulk/<member>`; `/mnt/bulk/pool`
  and `/mnt/bulk/cache` stay. bulk-mount.sh mounts every labelled disk at its wanted place (`want_dir`), swaps the branches of a RUNNING merge (`+>` the new path, `-` the old one, in /bulk and /mnt/bulk/pool; the cached-share
  merges name `/mnt/bulk/pool/<share>` and need nothing) and lets go of the old mount points with a lazy umount once no merge lists them (an open file keeps its mount until it is closed). bulk-mount.service is never restarted by a
  switch, so rebuild.sh runs bulk-mount.sh itself right after the switch when a disk is still mounted under /mnt/bulk (`move_bulk_disks`), and the reverse (`HS_DISKS_ROOT=/mnt/bulk`) after a rollback to the previous generation. At boot nothing is
  mounted yet, so nothing needs moving. Tested in an Incus VM: two readers (one through /bulk, one through a cached share) read their files to the end with the right checksums while the disks moved, a process with its folder in /bulk kept
  working, the second run changed nothing, the way back left no duplicate branch, a reboot mounted everything at the new place, detach and attach worked on the new layout. tests/bulk-switch.sh does the same with loop devices (root, mergerfs).
  Tests that build pools under /mnt/bulk set `HS_DISKS_ROOT` in tests/lib.sh. Outside this repo anything that names /mnt/bulk/data-NN (own scripts, Prometheus rules, restic include lists) has to follow; the Grafana dashboard json knows both.

- `hs pool <pool> import` (scripts/pool-import.sh, #181): a separate script, not a mode of manage-pool.sh, because the import shares nothing with its format paths
  and its `adopt` means SnapRAID. `pool-change.sh` hands plan|start of the action `import` straight to it. Never `-f` (a pool last used by another system is refused;
  a later issue designs an explicit path); the typed word is the name of a disk of the pool (nothing is formatted, the pool name would prove nothing).

## Backup and recovery

- `hs backup` (scripts/backup.sh, restic): repository `/mnt/backup/restic` on a plain ext4 disk
  labelled `backup` (`hs backup init <device>` formats it, creates the password in
  /var/lib/hs/restic-password, and tells you to save it elsewhere). The disk is mounted only
  while a command needs it (`hs-backup.service`, nightly 04:00, `now --scheduled` does nothing
  before init). In: every share under /bulk/shares and /bulk/sensitive unless listed in
  /var/lib/hs/backup-off (default off: pelican-backups, restored; `hs backup <share> on|off`),
  containers listed in /var/lib/hs/backup-instances (`hs backup ct <name> on|off`; their files
  are read from the mounted rootfs under /var/lib/incus/storage-pools/default/containers, so
  only while running), the domain controller as `samba-tool domain backup offline` (one tar in
  /var/lib/hs/backup-dc), and the host files (machine.toml, hardware-configuration.nix,
  /var/lib/hs, /var/lib/samba/private, SSH host keys, `vault-header`; `hs secrets` lists and fixes them). Extras: `hs backup offsite set <restic repo>|now|off` (second repository, same password, creds in /var/lib/hs/backup-offsite.env, copied after every nightly run with `restic copy`; failure only warns, the health check complains after 3 days); `hs backup drill [N]` restores N random files and compares them; the host snapshot also holds /var/lib/hs/backup-inventory (Incus instances/profiles/networks/storage, lsblk, zpool, zfs as text); VMs (2026-10-27, TODO B10): `hs backup ct <vm> on` works for Incus VMs: backup.sh `ct_kind` (incus query .type), `vm_backup` runs the dump hook (guest agent), `incus export <vm> $VMX/<vm>.tar --instance-only --compression none` (VMX = ${HS_VM_EXPORT_DIR:-/var/tmp}/hs-vm-export, fixed path so restic finds its parent), `restic backup --tag ct:<vm> --tag vm`, deletes the file; needs ~1.1x the VM's used size free there; the domain controller is skipped (samba file). Chosen over files-inside because restic cannot read a VM image consistently and files-inside needs a running guest with an agent; the cost is a crash-consistent image and the export time. `drill ct` skips `vm`-tagged snapshots for the container drill (`ct-image.py newest ct|vm`) and checks one VM per run by streaming `restic dump` into `tar -t` (index.yaml + an .img/.qcow2); booting a VM is manual. tests/backup-vm.sh. Not run against a real VM yet; /var/lib/hs/backup-dump/<container> = the dump descriptor (2026-10-27, TODO B9): one command per line (blank and `#` lines ignored; a `# dump:<name>` line marks the command below it so a recipe run again replaces it), each run inside the container right before its files are backed up, a failing one does not stop the rest but fails the run; format helpers in scripts/lib/backup-dump.sh (`dump_cmds`, `dump_declare`, `dump_remove`); recipes use `install_dump_tool [sqlite]` (pushes scripts/recipes/files/hs-dump to /usr/local/sbin/hs-dump) and `backup_with_dump <name> <cmd>` from recipes/_lib.sh; `hs-dump postgres|postgres-compose|sqlite|sqlite-tree` writes to /var/backups/hs/<name>/ via a temp name and moves only a non-empty result into place (immich, synapse, authentik, arr; seerr still has its own script via media_backup); tests/backup-dump.sh; `status` estimates the size of the included shares (share-sizes file or ZFS) against the disk. Snapshots are tagged `shares`, `host`,
  `ct:<name>`; retention 7 daily / 4 weekly / 6 monthly per tag (prune and a 5 % `restic check`
  on Sundays). State for the health check is /var/lib/hs/backup.state. No Rust/hs-ui part on
  purpose; hs manage-shares is handled elsewhere. Tests use HS_STATE_DIR, HS_BACKUP_MOUNT,
  HS_BACKUP_NO_MOUNT, HS_BULK, HS_BACKUP_HOST_FILES, HS_INCUS_ROOT; `init` works on a loop device.

- Safety net (cloud, not yet run on the server): systemd timers in configuration.nix: `hs-selftest-short` (Sat 01:30) and
  `hs-selftest-long` (1st, 00:45) run scripts/selftest.sh (`hs disk selftest short|long`, state /var/lib/hs/selftest.state);
  `hs-backup-drill` (15th, 05:30, only when /var/lib/hs/restic-password exists) runs `backup.sh drill 5`, which now writes
  `drill_ok=` (only when every file came back) and `first_ok=` is written once; `hs-system-gc` (Sun 06:30) runs
  `system.sh gc 30 --yes`. health-check.sh reports disks rated BAD by disk-health.sh --list, self-test schedules stopped
  (short > 14 days, long > 45), a drill older than 45 days (or none 45 days after `first_ok`). `hs doctor` also checks the
  system disk (>= 85 %), clock sync, DNS, the domain trust (wbinfo -t) and a pending kernel change. `hs secrets [fix]`
  (secrets.sh) lists the secret files by mode/owner (never contents) and which to store elsewhere. tests/safety.sh,
  tests/health.sh.

- Drill report and "last verified" (2026-10-27, TODO A6, not run on the server yet): the timer `hs-backup-report` (25th 08:00, after the drills of the 15th and 22nd; `onFailure` -> hs-notify-failure@; only with the restic password) runs `backup.sh report --scheduled`: reads backup.state (last_ok, drill_ok, drill_ct_ok/name, drill_vm_ok/name, drill_dc_ok, offsite_ok, used_pct) and the container-drill list, adds the guide count of `docs-verified.sh --summary`, and sends ONE push through notify.sh (high/problem when something is overdue: backup > 2 days, file drill > 45, container/VM/DC > 90, off-site > 3, a failed try in 35 days, disk >= 90 %; else low/info). It touches no disk and no restic. `HS_BACKUP_NOTIFY` replaces notify.sh in tests. "Last verified": `docs/verified.tsv` (guide file name, date; no row = never; no date is ever made up), set with `hs docs verified <guide> [date]` (scripts/docs-verified.sh), shown by docs-build.sh as one italic line under the title of every German guide (no HTML), counted in the report. tests/backup-report.sh, tests/docs-verified.sh.

- Disaster recovery: docs/Neuaufbau.md (German runbook: A system disk lost, B data pool lost, C server and backup disk lost). The
  restic password is deliberately NOT in the host snapshot (it is put back by hand). tests/recover.sh rehearses the data
  part in CI (back up, delete state/host files/shares, restore with plain restic and `hs backup restore --to /`, compare
  checksums). `backup.sh restore` chowns only the restored subtree: `--to /` (restore in place) must never chown the system.
  Parts marked "noch nicht erprobt" (incus admin recover, container and domain-controller restore) are untested.

- Automatic share snapshots (ZFS layout only; `shareSnapshots = true;` -> /etc/hs/share-snapshots, default off): the timer `hs-share-snapshots`
  (hourly, only with the option and not on snapraid) runs scripts/snapshots-auto.sh: per share `auto-h-<date+hour>` (keep 24), the first of a
  day `auto-d-<date>` (7), the first of a week `auto-w-<ISO year>W<week>` (4); older ones are destroyed, manual snapshots never. Shares in
  /var/lib/hs/snapshots-off are skipped (`pelican-backups` from the start; `hs share <share> auto on|off`). `hs snapshots [list|--dry-run]`.
  Snapshots hold deleted files, so they use pool space. tests/snapshots-auto.sh.
- Volumes attached to instances (#1408): `hs backup now` step "Volumes attached to instances" runs `hobnix backup-volumes run`
  (rust/hobnix-core/src/backup_volumes; scripts/backup-volumes.sh only renders its lines). A file custom volume of an instance in the backup
  (or one that was in before, list /var/lib/hs/backup-volumes; off list backup-volumes-off) is read from the Incus snapshot `hs-backup`
  (zfs: `mount -t zfs -o ro <dataset>/custom/default_<vol>@snapshot-hs-backup`; dir: bind of custom-snapshots/default_<vol>/hs-backup), mounted
  under /run/hs/backup-volumes/<pool>/<volume> and saved with the tags `volume` and `volume:<pool>:<volume>` (never `ct:`: restore ct takes
  the newest `ct:` snapshot). Block and ISO volumes are not covered; a known volume that vanished fails the run until `off`. The step comes
  before the host snapshot so that it holds the fresh list. ZFS names are from Incus' driver layout, not yet seen on hardware. tests/backup-volumes-rust.sh.
- Since #1443b the share lists of `--shares` and `--overview` come from `hobnix backup-read`; since #1443c also `--state` (the password state and `offsite_adopt_old` stay in Bash, before the call); since #1443d also `--snapshots` and `--find` (Bash keeps `need_repo`, the argument checks and `--repo offsite`; Rust gets the repository and the password FILE, runs `restic ... --json` through `ResticRead`); the Bash functions are the way back until the 0.15 beta box is ticked.
- #1443e (P7 step 5), what stays in Bash and why: `hs backup status` and `hs backup list` are terminal text through ui.sh (step, kv, line, translations, colours), and Rust prints no user text (ADR 0036), so `cmd_status` and `cmd_list` stay; `list` is also only `restic snapshots --group-by tags --compact | sed`, restic's own text. Only the data `status` read with `jq` moved: `hobnix backup-read stats --repo <dir> --password-file <file>` prints two lines, `snapshots<TAB>count` and `repo_bytes<TAB>bytes` (restic `snapshots --json` and `stats --mode raw-data --json` through `ResticRead`); `repo_stats` in backup.sh reads them, `human` formats, and the old `jq` calls are the way back (warning on stderr when hobnix failed). The destructive groups (init, now, restore, prune, ...) come last and keep the typed name; the output of `hs backup status` is byte-identical (fixtures status*.out).
- #1443f (P7 step 6a), `hs backup prune`: Bash keeps `need_repo`, the flock on fd 9 (the Rust child inherits it), `--dry-run` (its output is unchanged), every ui.sh message and `note_state pruned=`; the typed name of the backup disk (`backup_disk_name`, scripts/lib/backup-disk.sh: the kernel name behind the `backup` label link, the same word `backup-change.sh plan prune` prints as `confirm_name`) is asked in Bash BEFORE `apply` or the old delete code (`prune_confirm`: plan, `restic forget --dry-run`, `danger`, `confirm_name`, background-job offer; `HS_BACKUP_YES` skips it, `--yes` stays refused, the web job gets `HS_BACKUP_YES=1` through `HS_JOB_ENV`; `--dry-run` has no prompt and prints as before). `hobnix backup-prune plan --repo <dir>` only reads and prints `tmp_files<TAB>count`; `hobnix backup-prune apply --repo <dir> --password-file <file> --restic-running yes|no` deletes the leftover `*-tmp-*` files (std::fs: regular files only, anywhere under `data/`, links never followed or deleted), clears stale locks (`pgrep -x restic` stays in Bash and comes as the argument) and runs `restic forget --group-by tags --keep-daily 7 --keep-weekly 4 --keep-monthly 6 --prune` through `ResticPrune` (system/restic_prune.rs: a `Follower` passes restic's lines on while it runs; its error output goes to the terminal). Machine lines on stdout: `tmp_deleted`, `tmp_failed`, `unlock_all` (yes|no), `forget` (start|done); restic's text on stderr. FALLBACK RULE: Bash calls `plan` first (missing or failing binary: old code, nothing changed), then `apply` ONCE. Exit 0 done; 3 refused before any change, 126, 127 not run: old code. Any other exit (1, 101, ...) is final: `die` with the old text and the old code NEVER runs (tests/backup-prune.sh). The free space (`df`) stays in Bash, so `plan` has no `free` line. The nightly `forget` of `cmd_now` is not touched (its retention numbers stay in backup.sh).
- #1443g (P7 step 6b), `hs backup restore <snapshot|latest> <path>` (files; `restore ct`, `config restore`, `restore datasets|owner` are later steps): Bash keeps the arguments and usage, `need_repo` with the unmount, `restore_make_datasets` (ZFS create: a storage mutation stays with the storage port), the chown afterwards and every ui.sh sentence (`restore_refuse` maps a code to today's text; the Bash guards `snap_ok`, `tag_ok`, `restore_guard_state` stay as the way back and use it too). `hobnix backup-restore check --snapshot --tag --target --path --state-dir --ext-pub --ext-priv` only reads and prints `ok` or `refused<TAB>code<TAB>detail` (codes: bad_snapshot, bad_tag, no_target, not_full_path, pattern_or_dot, unresolved_place, unresolved_state, state_overlap; detail is the resolved place for state_overlap, else `-`); the same order as before and BEFORE `need_repo`. Places are resolved like `realpath -m` (backup_restore/resolve.rs: links followed where they exist, missing parts as written, a loop stays as written). `hobnix backup-restore apply --repo --password-file --snapshot --tag --target --path` runs `restic restore <snap> --tag <tag> --target <to> --include <path>` (nothing more) through `ResticRestorer` (system/restic_restore.rs, a `Follower`; restic's text moves from stdout to stderr, as for prune) and prints `restored<TAB>yes|no` (does `<to>/<path>` exist). FALLBACK RULE as for prune: `check` unusable (no binary, failure, other shape) -> the Bash guards, and `apply` is then not called; after `check` said ok, `apply` runs ONCE: exit 3, 126, 127 -> the Bash restic call; any other end is final (exit 1, the Bash restic call NEVER runs; tests/backup-restore.sh). The off-site repository (`--repo offsite`) and `R_EXTRA` (config restore) keep the Bash call. `--to /` (in place, overwrites the live files) shows a plan and asks for the typed path BEFORE `need_repo` and `apply` (`restore_confirm_in_place`, same code for Rust and Bash; `HS_BACKUP_YES` skips it; a background job is offered); every other target asks nothing.
- #1443l (P7 step 6, read), `hs backup verify`: Bash keeps the two steps, `need_repo` and the messages; `hobnix backup-verify run --repo <dir> --password-file <file>` runs `restic check --read-data-subset=10%` through `ResticPrune::check_subset` (system/restic_prune.rs, the same streaming `Follower` as prune; restic's text goes to stderr while it runs, stdin is null). It only reads (restic takes a shared lock). Exit 0 well; 1 restic failed (final); 3 refused before restic was called (no `config` file, password file not a file, bad arguments); 101 output lost. FALLBACK RULE: no binary, exit 3, 126, 127 -> the old `R check --read-data-subset=10%`; any other end of a run that started is final (`exit` with that status, the old check NEVER runs after it; tests/backup-verify.sh). The off-site repository (`--repo offsite`) and `R_EXTRA` (config restore from a disk) keep the Bash call.
- #1443i (P7 step 8), `hs backup restore ct <ct>` (partial containers): MOVED to Rust: `hobnix backup-restore-ct plan --repo --password-file --ct` (read only; the newest snapshot of tag `ct:<ct>` by time, the LAST on equal times, counts only when it has the tag `partial`, an older partial one behind a newer plain one is NOT looked for, as the old jq; `restic stats --mode restore-size` through `ResticRead`; prints `snapshot<TAB>id` and `size<TAB>bytes|-`, or `none`) and `apply --repo --password-file --snapshot --target --root [--path p]...` (`restic restore <id> --target <t> --include <root>` through `ResticRestorer`, now with an optional `--tag`; prints `missing<TAB>path` for each path not there afterwards). STAYS Bash: arguments, `need_repo`, the plan text, the typed name, the job offer, `ilock_hold`, the recipe run, `incus stop/start`, every message and die text. FALLBACK: `plan` unusable -> the old jq/python3 ctimg code (apply is still called); `apply` runs ONCE: exit 3, 126, 127 -> the old `R restore`; any other end is final (rc=1, the container is still started, same die text, never a second restore). `--repo offsite` and `R_EXTRA` keep the Bash code. No disk-layout or ZFS change; target stays `/` (HS_BACKUP_RESTORE_TARGET). tests/backup-restore-ct.sh.
- #1443h (P7 step 7), `hs backup init [<device>]` (the one command that erases a disk): ONLY the safety check moved. `hobnix backup-init check --device <path>` reads `lsblk -J -o PATH,FSTYPE,LABEL,MOUNTPOINTS <device>` through `DiskTree` (system/disk_tree.rs) and prints `ok` or `refused<TAB>paths` (the paths of the nodes in tree order, joined by a space). The rules are those of the old jq program: any node of the tree (disk and children, recursively) with a non-null entry in `mountpoints`, or fstype `zfs_member|linux_raid_member|swap|LVM2_member`, or a label starting `bulk-data-`/`bulk-parity-`; a refused node without a path joins to nothing, so it passes, as in jq. Odd answers (no JSON, no `blockdevices` list, a node that is not an object) make `check` exit 1 and Bash then runs the old `lsblk | jq` (`init_check_bash`). FALLBACK RULE: `check` unusable (no binary, exit != 0, another line shape) -> the old check; a Rust refusal is FINAL and dies with today's text (the old check does not run again). The fixtures in tests/fixtures/backup-init/ run through the jq program and through `check` with identical verdicts (tests/backup-init.sh). STAYS BASH ON PURPOSE: the plan, `--dry-run`, the typed name, `wipefs -a`, `mkfs.ext4 -L backup`, the password, `restic init`. Moving them adds a Rust path that erases a disk; that needs the owner's OK and a [lab] step with a real disk first. No change to the disk layout (ext4, label `backup`, `-m 1`) and none to ZFS.
- #1443k (P7 step 9), two READ-ONLY plans moved to Rust, nothing that writes moved. (a) `hs backup config` (the list): `hobnix backup-config list --repo --password-file --nixos-dir --file <name>...` prints `id[0:8]<TAB>time[0:16] with T as a space<TAB>held` per host snapshot in the order of `restic snapshots --tag host --json` (held = the `--file` names the snapshot holds in the order given, `, ` between, then `vendor/` when `<nixos-dir>/vendor/capabilities.lock` is there, else `-`). Instead of one `restic ls <id> <file>` per file it runs ONE `restic ls <id> <nixos-dir>` per snapshot (new `ls` of `ResticRead`, with a fake) and matches the exact lines (`machine.toml.bak` is another line; a restic that lists only one level gets a second `ls` of the vendor folder; a restic that ends with an error for a path says nothing, as the old pipe did). Bash draws the table with `thead`/`table` and keeps the old loop as the way back (`config_list_rust`: no binary, `--repo offsite`, `R_EXTRA`, or exit != 0 with a warning on stderr). Golden cases `config` and `config-not-set-up` on both passes. (b) `hs backup restore --to /`: `hobnix backup-restore datasets --repo --password-file --snapshot --tag --path --bulk --bulk-type-file` prints `none` or `create<TAB>bulk/<folder>/<name>` and `skip<TAB><folder path>` lines: the case on the path (the folder `shares|sensitive` or one share in it, a deeper path is none), tag `shares`, not snapraid, `zfs` installed (`Zfs::is_installed`), the names one level below from `restic ls <snap> --tag <tag> <path>`, skipped `*.deleted-*`, `lost+found` and the reserved names (case-insensitive), an existing dataset (`Zfs::dataset_exists`: `zfs list -H -o name`, read only), a plain folder with files. Anything the old code could not do the same way (a control character or a backslash in a path, a name with U+0130, restic or zfs failing) is exit 1 and the old Bash decision runs (`restore_datasets_plan_bash`). STAYS Bash on purpose: `zfs create -p`, `chown adminuser:users`, `chmod 2775`, every message and the die text (storage writes and ownership stay with the storage port, issue #1860), and `config restore`. The test `tests/backup-restore-datasets-agree.sh` runs one table of cases on both decisions and compares text and calls; `tests/backup-restore-datasets.sh` passes on both paths. The fakes of the tests need their paths written in: the Rust program runs them with a cleared environment.
- #1443m (P7 step 10), `hs backup drill [N]` (files; `drill ct` stays Bash): `hobnix backup-drill files --repo <dir> --password-file <file> --count N --target <folder>` picks N different files with data from `restic ls --json latest --tag shares` (system random source /dev/urandom, no bias), restores exactly those with ONE `restic restore latest --tag shares --target <folder> --include <f> ...` (RestoreCall.includes is a list now; restic's stdout is dropped, its stderr goes to the terminal) and prints `identical|changed|gone|missing<TAB>path<TAB>size` (`-` for no size; tab, line feed, carriage return and backslash in a path are escaped). Rust refuses a target that is not an empty real folder, never follows a link below it (a `..` or a link in the path is `missing`), writes nothing itself and compares the live file (a link to a file counts, as `[ -f ]`) by streaming. Bash keeps `mktemp` (drill_tmp, also removed by cleanup()), every sentence (drill_report, one place for both ways), `note_state last_drill/drill_ok` and the die texts. Exit 0 table; 3 nothing restored (arguments, restic's list failed, no random number, target not empty, restic not found) and 1 (an older hobnix that does not know the command) and 126/127 -> the old Bash pick and restore; exit 0 without a row counts as not run too; 4 no file to try -> `No file in the newest shares backup to try.`; 5 the restore failed -> `The restore itself failed.` (final, the old restore never runs); anything else is passed on. `--repo offsite` and `R_EXTRA` keep the Bash code. A `missing` row counts as bad (no `drill_ok`). Difference: the step `Restoring the files into a temporary folder` is said before the call, so the no-file case prints it before its message (the old code did not); a file whose name has a line feed was split in the old pick, here it is one file. tests/backup-drill.sh (fake hobnix cases always, real binary in the `rust` job).

## Encryption and vault

- Encryption (scripts/lib/crypt.sh, scripts/unlock.sh): one passphrase for every LUKS disk and
  every encrypted ZFS pool. `hs manage-pool --encrypt` = LUKS2 under the ext4 of new snapraid
  data/parity disks (mapper `hs-<12 chars of the LUKS uuid>`; labels live inside, so
  bulk-mount.sh needs nothing new) and `zpool create -O encryption=aes-256-gcm -O
  keyformat=passphrase -O keylocation=prompt`; adopting also opens LUKS disks. The server's
  LUKS disks are listed in /var/lib/hs/luks-uuids (other people's LUKS disks are never opened);
  /var/lib/hs/disk-key (optional, `hs unlock --setup-key`) makes the boot unlock itself.
  hs-unlock.service (DefaultDependencies off, before zfs-mount/bulk-mount/incus/samba) runs
  `unlock-boot.sh --boot` (`unlock.sh` until step W7 of #1339, below): nothing encrypted -> no-op; locked -> /run/hs/storage-locked, a push
  message, and incus, zfs-mount, samba-*, bulk-mount and the bulk timers (ConditionPathExists
  "!/run/hs/storage-locked") stay down until `hs unlock` starts the units in
  /etc/hs/unlock-units. Fails open: without the marker everything starts as before. candidates() (lib/crypt.sh crypt_disk_class: own = this server's, ambiguous = same UUID on two closed devices: both never offered; foreign / copy of our vault: offered)
  with the note "[encrypted: not this server's, holds data]" and a danger line in the plan; adopting lists them as "[encrypted]". Tested with a
  stand-in for `cryptsetup open` (the sandbox has no device-mapper): real luksFormat/passphrase
  checks, mapper faked with plain loop devices; ZFS only as a dry-run command.

- Vault instead of an encrypted system disk (2026-10-06, done on the real server; docs/PLAN-vault.md = contract, docs/Vault.md = guide,
  docs/Vault-Umzug.md = how the server was moved): the system disk is plain (ESP, a 10 GiB LUKS2 partition `vault`, ext4 root) and boots
  to SSH on port 22 without a passphrase. Everything sensitive lives in the vault: LUKS label/ext4 label `hs-vault`, mapper `hs-vault`, mounted
  at /var/lib/hs-vault (`HS_VAULT_DIR`), found by the UUID in /var/lib/hs/vault-uuid. Secrets are files `<vault>/secrets/<name>` with symlinks at
  /var/lib/hs/<name> (restic password, UniFi key, disk key, ...), bind folders `<vault>/bind/<name>` (Samba's /var/lib/samba/private is bind-mounted
  from it); /var/lib/hs/vault-binds lists them. The passphrase is the same as the data disks'. `hs vault status|list|init|open|close|move|bind|
  header-backup` (scripts/vault.sh, scripts/lib/vault.sh; `vault_bind_add` compares a copy with `vault_tree_sig`, not `diff -r`, which cannot
  compare Samba's stale sockets). The LUKS header copy /var/lib/hs/vault-header is in the host snapshot; the restic password is not.
  Consumers read secrets through scripts/lib/secret.sh (`secret_state`, `secret_locked_exit`, `secret_prepare`): a closed vault gives
  "locked", never "missing". Unlock order (scripts/unlock.sh): the vault first, then the LUKS data disks (key file inside the vault when
  there is one, else the same passphrase) and the ZFS keys, then the units in /etc/hs/unlock-units. `hs-unlock.service` at boot only
  writes /run/hs/storage-locked and pushes; `hs-unlock-alarm.service` repeats the push after network-online (every 15 s, 40 tries) because
  the boot one is sent before the network exists (`hs sys unlock alarm`, HS_NOTIFY_STRICT=1 makes notify.sh fail so the loop knows). Unlock from
  a PC: `homeserver unlock` (separate repo homeserver-cli, runs `hs sys unlock stdin`). `hs update`/`hs rebuild` refuse while locked
  (`refuse_if_locked`, scripts/lib/locked.sh). `hs unlock` still opens LUKS devices it does not know (the old encrypted system disk got opened
  and recorded once): TODO. Test knobs: HS_VAULT_OPEN=1, HS_VAULT_DIR; tests/vault.sh (root, CI), vault-consumers.sh, unlock-alarm.sh.
  Push messages (notifyUrl, must NOT be a service on this server: every container is down while locked; public ntfy.sh with a random topic):
  urgent "unlock needed", "started" (only with an open vault, scripts/power-notice.sh, `hs-boot-notice`), "rebooting"/"shutting down" low
  (`hs-shutdown-notice`, ExecStop), "unlocked" low. A /var/lib/hs/notify-url written by `hs recipe ntfy` wins over machine.toml. Moving the
  system to another disk: partition the same way, rsync `-x` the root, new UUIDs in hardware-configuration.nix, `nixos-rebuild boot
  --install-bootloader` in `nixos-enter`, `dd` the closed vault partition (same LUKS UUID: never have both disks connected for the boot), unplug the old disk.

## Interface (hs-ui)

> Removed on 2026-10-22 (the web interface replaced it). Kept as history; the paths below (pkgs/hs-pool, the Rust tabs) no longer exist.

- The interface is one program, `hs-ui` (pkgs/hs-pool, Rust, ratatui): plain `hs` on a terminal
  starts it (as root), `hs monitor`, `hs manage-pool`, `hs manage-users`, `hs manage-shares` and
  `hs manage-ct` start it on their tab. src/main.rs is the frame (tab bar, key line, problem
  count from `health-check.sh --dry-run` in a background thread); each tab is a file in
  src/tabs/ implementing the `Tab` trait from src/ui.rs: overview, disks, users (the tab is called Permissions), shares,
  instances, backup, jobs, logs, commands (order: Overview, Disks, Instances, Shares, Users,
  Backup, Jobs, Logs, Commands; the Pools tab is gone, the pools are cards of the Overview). Every tab opens in view mode (nothing can be changed), `e` enters edit
  mode, esc leaves it; tabs switch with the digits or with `Tab` / `Shift+Tab` (next / previous, round the ends), in view mode only: a tab that needs `Tab` itself must be busy while it does, none does today. src/theme.rs holds the
  colours (Catppuccin Mocha). While /run/hs/storage-locked exists (encrypted storage not
  unlocked after a boot) the frame shows a red LOCKED badge and `U` runs `hs unlock` on the
  terminal, then every tab reloads (the marker is read directly, no script). The rule for all tabs: "the Rust side only draws, the script
  acts": every script has machine-readable list modes and `--dry-run`, and a change that asks
  something (pool name, password) is run on the normal terminal (`Flow::Run`). Render tests
  (`cargo test -- --nocapture`, on the server: `nix-shell -p cargo rustc gcc`) print each tab
  as text. No tab waits for a script: `load()` only starts `Job`s (ui.rs, a thread plus a
  channel), `poll()` takes what arrived; all tabs load at start; per-item details (storage of
  every instance, access list of every share, both pools) are read once into a map so moving
  a cursor never runs a script. Only user-triggered changes run scripts in the foreground. install.nix has no hs-ui: the base system uses manage-pool.sh's whiptail menus
  (`--plain`).

- Loading (main.rs `Shell::queue`, `feed`, `show`, `reload_everything`): the visible tab reads first, the other tabs one at a time behind it while nothing is reading (they all
  started at once before, and the scripts of the Overview, Shares, Containers ... made the visible tab wait for the slowest). A tab that was not read yet starts at once when it is
  opened. Timings as root on the server: monitor.sh --disks 0.24 s (0.16 with the exporter), manage-pool.sh --info/--members 0.34 to 0.40 s each; the Disks tab runs its five readings in parallel.
  `hs timing` (scripts/read-timing.sh, root) times every read the tabs make at load and prints them slowest first; measured on the server 2026-10-08: everything under 0.5 s except `sys status` 2.2 s and `sys shares overview` 1.8 s, which now run their independent sources side by side (the doctor 3 s and `backup snapshots` 0.9 s only run when opened), so the state database is NOT needed for speed. Timing: `HS_UI_TIMING=<file> hs-ui ...` (e.g. `sudo env HS_UI_TIMING=/tmp/hs-ui.log hs`) appends one line per event (start, first frame, tab shown, each `hs sys` call with its time, the Disks data arriving) to that file; src/timing.rs.

- Overview (plan: docs/PLAN-overview.md, phase 1 built): `overview-status.sh` (`hs sys status`, tests/overview-status.sh) prints one fact per line (backup state and age, encryption, the bulk-sync and scrub timers, upload cache, disk health findings, instances running, hottest disk, last disk event) and the interface chooses words and colours; the Overview tab (src/tabs/overview.rs) reads only `hs sys` (status, pool info and members of both pools, jobs running) and shows cards: Server (/proc), a card per pool (state, capacity bar, last sync, encryption/filesystem summary, problems of the pool, its members), Status, and the background jobs; it does not repeat the problems (the frame shows them). It REPLACED the Pools tab (src/tabs/pools.rs stays only for the parsers: `PoolData`, `parse_members`); a pool is changed in the Disks tab. Phase 2 (`e`, src/tabs/overview_change.rs): update the parity (`system-change.sh plan|start sync`, `bulk-sync.sh`) and scrub a pool (`scrub --pool <pool>`: `bulk-sync.sh --scrub` on SnapRAID, `zpool scrub` on ZFS) are jobs with the usual review and progress (tests/system-change.sh); doctor, cleanup report, settings and the support bundle (`sys system doctor|cleanup|config|report`) open in a scrollable LogView inside the tab. Phase 3: `system-change.sh plan|start update|rollback|gc` — the update's plan is `update-preview.sh --no-build` (new commits, diffstat, new machine.toml options, a checkout that would stop it; refused while the storage is locked or without a network), the job is `update.sh` with the live log of the progress view; a rollback is red and the word `rollback` is typed; garbage collection asks how old (7, 14, 30, 90 days) and runs `system.sh gc N --yes`. No console command is left in the Overview.

- Users (plan: docs/PLAN-users.md, phase 1 built): `user-access.sh` (`hs sys users access <user>` / `group-access <group>`, tests/user-access.sh) lists the shares a user or group reaches and through which ACL entries (the user himself, any of his groups, Everyone; the best level wins, a `denied` entry wins over everything); it reads the ACL of every share, so the interface asks for it only when a user is opened. The Permissions tab (src/tabs/users.rs, called Users until 2026-10-08; `hs-ui --tab users` still opens it; the old tab and its console keys are gone) has three panels: the choice (Users or Groups), the list of what was chosen (built-in groups hidden until `a`, `/` is the Table filter) and the information about the selected one (his groups or the group's members, and the shares reached with the entry that gives them); `←` `→` move between the panels, `↑` `↓` inside one, `Tab` is the shell's (next tab); the information loads by itself when the cursor has rested 0.3 s (every share's ACL is read for it) and is kept until the lists are read again. Edit mode (`e`) is a menu whose entries hand the terminal to the console command (`hs user <user> passwd|lock|unlock|groups|remove`, `hs user add|flush`, `hs group add|<group> remove`): Phase 2 (`user-change.sh plan|start <name> <lock|unlock|group-add|membership|flush>`, `hs sys users plan|start`, tests/user-change.sh; src/tabs/users_change.rs): lock and unlock, new group, the cache flush and the groups of a user / members of a group (a staged table with `/` filter, one review, applied one by one by `user-change.sh apply` and followed by a flush; Domain Users and Administrator in Domain Admins are refused) are flows; Phase 3 (the same script and flow): `password`, `user-add [--full]` (a masked field in the interface; `start` reads the password from the first line of standard input into a 0600 file under /run/hs that the job `user-change.sh apply-secret` reads once and deletes, then `manage-users.sh --password|--add ... --stdin` pipes it into samba-tool, whose getpass falls back to stdin without a terminal; never an argument, not in the plan, dropped from memory when the job has started), and the red `user-delete` / `group-delete` (typed name; `manage-users.sh --delete|--group-delete ... --yes` in the job; the plan lists his groups and shares, or the members and the shares with an entry). No console command is left in the Users tab.

- Shares (plan: docs/PLAN-shares.md, phase 1 started): `share-overview.sh` (`hs sys shares overview|mounts <share>|history <share>`, tests/share-overview.sh, needs jq) lists every share with the six fields of `manage-shares.sh --list` plus backup, disks (SnapRAID: data-01,data-02; ZFS: the pool) and the instances that mount it (`name(ro|rw)`, one `incus list -f json`; a mount of a folder inside a share counts for the share); `history` = ZFS snapshots (auto|manual), empty on SnapRAID.
  The Shares tab (src/tabs/shares.rs): list with detail pane, `Enter` opens `Shares › media` (access from `sys shares acl`, mounts, history; the size is measured on opening with `sys shares measure <share>` = `manage-shares.sh --measure <share>`, which rewrites only that share's line of share-sizes). Edit mode (`e`, src/tabs/shares_change.rs) is a menu: backup on/off, upload cache, rename, snapshot, roll back (red, typed name), automatic snapshots and repair are native flows over `sys shares plan|start <share> <action>` (scripts/share-change.sh, tests/share-change.sh: plan lines like pool-change.sh, every start a job, rename and cache warn which instances restart); permissions are a staged table (`sys shares plan <share> perm --set <sid>=<level>`, one review with old to new) and a new share is a form (`add --kind ... [--ct --path --as]`); restore from the backup is a flow too (`restore --snapshot <id|latest> [--path <inside>]`: snapshots from `sys backup snapshots` = `backup.sh --snapshots`, the files land in the share `restored`, the job runs `share-restore.sh --yes`); no console wizard is left in the tab. Delete (red, typed name) runs scripts/share-delete.sh: the instances that mount the share lose that device, `manage-shares.sh --rename <share>.deleted-<date>` renames the folder on every disk (checked first with its own dry run, so a refusal such as an active upload cache changes nothing), then the Samba share of the new name is removed; nothing is erased, `sync-shares.sh` lists `*.deleted-*` folders as kept and never publishes them (tests/share-delete.sh). A kept folder is removed for good with the red action `purge` (`share-change.sh plan <name>.deleted-<date> purge`, `share-purge.sh`: rm -rf on every data disk under the bulk lock, or zfs destroy -r; `sys shares deleted` lists them with their size; tests/share-purge.sh).

- Instances (plan: docs/PLAN-instances.md, phase 1 started): `manage-ct.sh --list` has two more fields at the end (bindings count, last start in UTC); `ct-bindings.sh <ct>` (`hs sys ct bindings <ct>`, tests/ct-bindings.sh, needs jq)
  joins an instance's storage (manage-ct.sh --storage) with pool, the disks the folder lives on (SnapRAID: /mnt/bulk/data-*/...), measured size (share-sizes), backup flag (backup.sh --shares), upload cache and the other instances that mount the same folder (one `incus list -f json`).
  `ct-change.sh plan|start <ct> <action>` (`hs sys ct plan|start`, actions start stop restart snapshot restore delete-snapshot add-storage remove-storage set ip update delete create, tests/ct-change.sh; a delete job runs `manage-ct.sh --delete --yes`) is the Instances counterpart of pool-change.sh: same plan lines, `danger` + `confirm_name` (the instance) only for restore and delete-snapshot, every start is a background job.
  The Instances tab (src/tabs/instances.rs; edit mode in src/tabs/instances_change.rs: instance, action, snapshot/storage/details, review, progress, the Disks flow pattern over `sys ct plan|start`; settings, fixed address, update, delete and create are further actions of the same flow; `l` opens the logs on `widgets/logview.rs` (`sys ct logs <ct>`, followed every 2 s); update-all, the Docker pane and a Logs tab are still to do) REPLACED the Containers tab in the tab bar (`hs manage-ct` opens `--tab instances`; the old src/tabs/containers.rs is deleted). It reads `sys ct list` every 5 s (cursor stays on the instance) and, on Enter, `sys ct bindings|snapshots|users <ct>` in parallel; `widgets/scrolldots.rs` draws the page dots on the bottom border of scrollable panes.

- UI rebuild (2026-10-07, docs/PLAN-ui-rebuild.md; the Disks tab is the pilot, the other tabs are still the old style and not run on the real server yet).
  This SUPERSEDES the next bullet (Disks tab edit mode) and the rule "tabs read the scripts directly": the interface calls ONLY system commands
  (`hs sys ...`, rows of kind `sys` in registry.tsv; never a script path, never a `user` row); the Disks tab lists them in `SYS_COMMANDS` (drift test
  against registry.tsv). Contract of a change (scripts/pool-change.sh, `hs sys pool plan|start <pool> <add|adopt|replace|remove|convert>`, plain
  key<TAB>value lines, never asks, tests/pool-change.sh): `plan` = `manage-pool.sh --dry-run` sorted into status/needs/reason/heading/step/note/warn/
  danger/command/confirm_name/long/option lines (exit 0 ok, 1 refused, 2 something missing); `start` needs `--confirm <confirm_name>` (the typed name is
  checked by the system layer too), a passphrase comes on stdin into a 0600 file, it runs as a background job and prints the unit; `hs sys jobs tail
  <unit> [N]` = state/exit/line/next for the progress view. The Disks tab (src/tabs/disks.rs) has no pool pane (the Overview shows the pools) and no
  `Flow::Run`: edit mode is a full-height blue frame with a breadcrumb: pool, action (per layout), role, disk, new disks, options (from the plan's
  `option` lines), review (red when the plan has a danger line; the disk name is typed), progress (blue running, green done, red failed; esc leaves, the
  job keeps running). Components in src/widgets/ (table with column priority and display width, `.filterable()` = `/` filter inside the table (`typing()`, `filter_suffix()`; `selected()` is the index in the rows that were set) and page dots (`widgets/scrolldots.rs`) on the bottom border of every `Table::draw` that does not fit, plan, dialog with ConfirmName, frame with breadcrumb,
  menu, options, progress, keymap; each has render tests); Ctrl+C (shell `cancel_key`, `Tab::cancel`; raw mode gives it as a key) closes the help/problem list, then cancels the open dialog/flow/edit mode, and quits only from the plain view; the bottom line shows `[⌘C]` (icon `Icon::Ctrl`, the Command symbol; nerd U+F0633); colours: green = view/focus, blue = edit mode, red = cannot be undone. Icons (src/icons.rs):
  `icons = "unicode" | "nerd" | "ascii"` in machine.toml -> /etc/hs/icons (HS_ICONS overrides), the unicode locks are 2 cells wide (the table measures display
  width); the console scripts do not use icons yet. Tests that run a fake `hs` use `bash`: on Windows set HS_TEST_BASH to Git's bash (the bare `bash` is WSL's).

- Disks tab edit mode (`m`: add, replace, remove, convert (snapraid only), other disk, adopt (snapraid only)) asks
  NOTHING inside the screen any more: it picks the pool (and the member for replace/remove/convert) and Enter hands the
  terminal to the console wizard `hs pool <pool> add|replace <member>|remove <member>|convert <member>` (adopt = `hs pool bulk
  add --role adopt`) through `Flow::Run`, and every tab reloads afterwards (`Tab::reload_all`). The rows are not `guided`
  (the tab builds the member argument itself when the row exists, like `t`; no row = a message, no in-tab fallback); the four
  rows are in the tab's `HS_COMMANDS` (drift test). The keys space, `x`, `g`, `o`, `r` are gone (the console asks: role, disks,
  filesystem, encryption, typed confirmation of the disk name, job offer); the tab no longer reads `manage-pool.sh
  --list-disks` or `--dry-run`. "Other disk" stays in the screen (temp-disk.sh). A disk labelled
  `backup` is never offered as free (manage-pool.sh, temp-disk.sh; tests/backup-disk-hidden.sh)
  and monitor.sh shows its role as "backup disk". The tab also merges the state database (`sys state disks`, by serial) into the table: missing disks are rows, worse ones are flagged, `f` on a missing disk asks (press `f` again, any other key cancels) and then runs `hs sys state forget <serial>`; the tab starts no user command.

- Backup tab (plan: docs/PLAN-backup.md, all phases built; src/tabs/backup.rs) reads only `hs sys backup state|overview|snapshots [<tag>]` = `backup.sh --state` (key<TAB>value: configured, last_ok,
  last_try, status, used_pct, snapshots, repo_size, disk, browse, offsite, offsite_ok, last_drill, drill_ok, next; `vault closed` when the vault is shut), `--overview` (kind shares|sensitive|ct|always, name,
  on|off, bytes or -) and `--snapshots [shares|host|ct:<name>]` (tests/backup-read.sh, no restic needed); view = two cards (backup, copies) + the list, Enter opens an entry with its snapshots; edit mode (`e`, src/tabs/backup_change.rs) is the usual flow over `hs sys backup plan|start` (scripts/backup-change.sh, tests/backup-change.sh, nothing red): switch a share or instance in/out (`toggle --name --kind shares|sensitive|ct --to on|off`), back up now (warns when the timer starts within 30 minutes), verify, restore drill, browse on/off, each a job with the progress view; the off-site copy is `offsite-set --repo <restic address>` (one form; the credentials stay in /var/lib/hs/backup-offsite.env written by hand, the plan warns when a b2/s3/... address has no file), `offsite-now`, `offsite-off`; restoring files is the Shares tab's restore flow (`shares_change::Change::restore`, started without its action menu for the share under the cursor, job `sys shares start <share> restore`), so no console command is left in the tab; `init --disk <id>` (RED, the kernel name of the disk is typed; the disks are the free ones of `sys pool disks`; refused while a disk labelled backup is plugged in, with a closed vault, or when `backup.sh init <dev> --dry-run` refuses; the job runs `backup.sh init <dev> --yes`, and as a job (HS_CALLER=job) it prints WHERE the password is, never the password itself, because a job's output goes to the journal) formats a disk as the backup disk. `backup.sh init` takes `--yes` (= HS_BACKUP_YES). The old `--shares` stays. None mounts the disk, both exit 0 before init, and they
  must stay machine-readable. `backup now` records snapshots/repo_size in backup.state. Edit
  mode toggles shares/containers; now, restore and browse run on the terminal.

- Commands tab (plan: docs/PLAN-commands.md, all phases built; src/tabs/commands.rs): three panels like the Permissions tab: the topics, the commands of the topic (`/` searches every topic at once) and the details (what it does in the server's language, the command, the tab that does the same, whether it asks, whether it is a long job, an old name's new command). The first topic is **Only in the console** (the commands no tab covers: vault, ssh-key, net, secrets, config set, ...), then Instances, Shares, Users and groups, Disks and pools, Backup, Jobs, System, Security, Network, Documentation hold the commands a tab covers; `a` adds the topics System commands and Old names. `←` `→` between the panels, `Tab` is the shell's. Every current user row of registry.tsv carries the flags `topic:<slug>` (instances shares users disks backup jobs system security network docs) and, where a tab of the interface does the same, `tab:<slug>` (overview disks permissions shares instances backup jobs logs); and `reads` (only reads) or `changes` (may change the system; the details and the review say so), tests/commands.sh and a Rust test fail for a new row without a topic, without reads/changes, or with an unknown name. Legacy rows (`legacy:` is the LAST flag: the shell reads the text up to the end) carry neither. `Enter` runs the command on the terminal and comes back; a command with `<value>`s in its path opens a small form first: each value a choice from the real names (`<share>` from `sys shares overview`, `<ct>` `sys ct list`, `<user>` `sys users list`, `<group>` `sys users groups`, `<disk>` `sys monitor disks`, `<pool>` fast and bulk) with the `/` filter, any other word a text, then optional further arguments (the new name), then the exact command line with what it does to the system; `Enter` runs it, esc goes a step back, Ctrl+C closes it.

- `hs jobs` (scripts/jobs.sh; `--list` = unit.service, description, next, last, ok|failed|never;
  `jobs.sh <unit>` = journal) feeds the Jobs tab (plan: docs/PLAN-jobs.md, all phases built, src/tabs/jobs.rs: `hs sys jobs list|running` as two tables with the `/` filter, Enter opens a job with `sys jobs show <unit>` (`jobs.sh --show`: unit, description, state running|ok|failed|never|unknown, exit, started, last, next, command; hs-* units only) and its journal in a LogView followed every 2 s while it runs (`sys jobs log <unit> [N]` = `jobs.sh --log`, plain lines); no console command is left, edit mode `e` (src/tabs/jobs_change.rs, `hs sys jobs plan|start stop|run <unit>` = scripts/jobs-change.sh, tests/jobs-change.sh, hs-* units only): stop a running job (blue; RED with the typed word `stop` for jobs that change disks: hs-job-pool-*, system sync/scrub, hs-bulk-sync/scrub, backup init, share purge; the stop is done at once, `status done`) or run a scheduled one now (`systemctl start --no-block`, the progress view tails the unit), or show its log; the Logs tab: `src/tabs/logs.rs`, read only, `hs sys logs units|show` = scripts/logs.sh (tests/logs.sh): the host journal in a LogView followed every 2 s (not while you scroll), `u` unit (all, the hs jobs, incus, samba, ssh, zfs, the kernel), `l` level (errors, warnings and worse, everything), `t` time (the last hour, today, since the boot), `/` searches the lines shown; digits 1-9). The Overview has a
  Status pane (background Job, "-" when data is missing): backup age, encryption, last parity
  sync/scrub, upload cache fill, disk-health WATCH/BAD. The problems of
  health-check.sh are a fixed panel on every tab (right column from 140 columns, otherwise a
  bottom strip; green "No problems" when none; each row shows the fix command it names as
  `-> hs ...`); key `f` (view mode, only when there are problems) opens the list, enter runs the
  first `hs <words>` of the line on the terminal. `p` no longer exists. `?` (view mode) is a help
  overlay: the tab's keys plus the global ones. The former Pools tab (gone: only its parsers stay in src/tabs/pools.rs, the pools are cards of the Overview) showed
  fast/bulk from `manage-pool.sh <pool> --info` and `--members` (parsers accept appended fields)
  and launches the user commands of registry.tsv on the terminal: `a` `hs pool <pool> add`, `e`
  `hs pool <pool>`, with the member pane focused `x` remove, `R` replace, `c` convert (snapraid
  data disks), `s` `hs pool bulk sync` (snapraid); the corner shows the command. The Commands tab is
  built from scripts/lib/registry.tsv (user rows grouped by first word, `a` also shows `sys`, help
  in the language of HS_LANG or /etc/hs/language, enter runs `hs <path>` unless the path has
  `<placeholders>`); without the file it lists the scripts. Everything the interface starts
  (ui::run, the background reads) gets HS_CALLER=ui, so `sys_guard` stays quiet; Flow::Run (the terminal handover) does NOT set it: a person sits there, and the scripts ask their questions (filesystem, encryption, guided dialogues, long-job offer).
  src/registry.rs is the shared registry parser (loaded once in main.rs, `Rc<Registry>`); a tab
  adopts a user command with `if let Some(cmd) = registry.command(&hs, &["share", name, "rename"])`
  returning `Flow::Run` before its old in-tab flow, so the interface can run AHEAD of the cloud's
  commands: no row in registry.tsv = nothing changes. `command()` only matches rows flagged
  `guided` (flags column: the script asks for what is missing and works without arguments);
  rows such as phase 2's `share <share> rename` (needs the new name) are NOT launched until
  they are flagged, so a form never turns into a usage error (docs/COMMANDS-DESIGN.md, "Contract
  with the interface"). First adopter: the Shares tab (`R` rename,
  `c` cache, `a` add -> rows `share <share> rename`, `share <share> cache`, `share add`).
  The Shares tab shows a Backup column (on/off/`-`, read in the background from `backup.sh --state` + `--shares`, `-` until `configured=yes`) and edit mode `b` toggles the selected share through the registry row `hs backup <share> on|off` (not a guided row: the tab supplies on/off itself, like `t` in Disks; `Flow::Run` with pause, the list reloads afterwards).
  Registry-first keys so far (each needs its row flagged `guided`, else a message): Disks view
  `h` `hs disk <name> health`, `v` results, `D` `hs disk replace`; `t` asks short/long and runs
  `hs disk <name> test short|long` (the one exception: the row is not guided, the interface
  supplies the argument itself when the row exists; `h` no longer switches pool in the Disks view,
  use Tab/`l`/arrows); Shares edit mode `R` rename, `c` cache, `a` add, `O` `hs share repair`
  (after a confirm), `P` `hs share <share> perm`, `B` `hs share <share> restore` (guided: asks
  folder, snapshot, confirmation; view and edit mode); Users and Containers hooks for the phase 3 rows
  (`user <user> passwd|remove`, `group <group> remove`, `ct <ct> remove|logs|console`, and
  dormant ones for the rest, table in docs/COMMANDS-DESIGN.md section 12; `L` logs and `C`
  console only exist through the registry).
  Phases 4/5 (cloud: `hs health|report|doctor|system|config|net|job|migrate|first-run`, old names
  marked `legacy:<new command>` in the flags column: still work, hidden from `hs help`, a tip for a
  person at a terminal, none for HS_CALLER=ui): the Commands tab hides legacy rows until `a` (then
  dimmed with `-> hs <new>`); Pools `s` runs `hs pool <pool> sync`, Jobs `F`/`l` run
  `hs job follow|log <unit>`; Overview view-mode keys `d` doctor, `u` system update (asks with a
  second `u`: it pulls and rebuilds), `P` report, `g` config list, each only when the registry has
  the row. DRIFT RULE: every `hs` command a tab launches is listed in that tab's `HS_COMMANDS` and
  must exist in scripts/lib/registry.tsv as a non-legacy `user` row, or `cargo test` fails
  (main.rs `every_command_the_interface_builds_is_in_the_registry`); hooks that wait for a row
  go in `PENDING` (printed, not failing): `ct <ct> edit`, `user <user> groups`.
  `manage-pool.sh <pool> --members` is `name, bytes, state, group, fs, enc` (fs ext4|xfs|btrfs|zfs|-,
  enc luks|zfs-native|-; "-" without root); the Pools tab shows them as FS/ENC columns plus a summary
  line ("all data disks: xfs, encrypted (luks)", "mixed filesystems ...", "unknown"), the Disks tab in
  replace/remove mode; parsers still accept the old 4-field form.

- `/` filters the lists of every tab (Shares, Users and groups together, Disks, Containers,
  Backup): `Filter` in src/ui.rs (`/` types, enter keeps, esc while typing clears; `busy()` is
  true while typing so the shell hands over every key). A tab keeps the full list (`all`, ...)
  and shows a filtered copy (`shown`, ...); background jobs read the full list. In the Disks tab
  `/` works on the disk list and the Other mode, the filter resets when the mode changes, and a
  SELECTED disk is never hidden by it (it is part of the plan). Not filtered: the Members pane
  and the Storage pane of Containers.

- manage-ct.sh and manage-users.sh use lib/ui.sh for their messages for people (`fail` for errors that exit 1, `ok`/`note`/`warn`, `ask` for
  the typed delete confirmation); every line the interface reads (`--list`, `--storage`, `--snapshots`, `--groups`, `--users`) and every `--dry-run`
  line is still a plain `echo`/`printf` and must stay one. tests/manage-legacy.sh checks both sides with a fake incus. Still plain:
  manage-shares.sh, create-share.sh, manage-pool.sh (whiptail in the base install).

## Commands, registry and language

- Users and groups: scripts/manage-users.sh runs samba-tool inside the domain controller
  instance (`dc1`, override with HS_DC) and reads users and groups with two ldbsearch calls
  (LDIF is unfolded and base64 values decoded there). Passwords are typed on the terminal
  straight into samba-tool, never passed through the script or the interface. It replaced the
  LDAP Account Manager container (`lam`). `--flush` = `net cache flush` on the file server.

- Language (`language = "de"` in machine.toml -> /etc/hs/language; `HS_LANG` overrides for one call;
  default "en"): scripts/lib/i18n.sh, sourced by lib/ui.sh. English text is the key; `ok/note/warn/fail/
  step/ask/confirm/spin/choose/say/die` look their static text up in scripts/lib/i18n/<lang>.tsv
  (English TAB translation, `\n` = line break); a text with values is written
  `ok "$(t 'Copied %s files' "$n")"` (sequential %s/%d, so the German keeps the order); no entry = English.
  Command descriptions come from `# help.de:` (next to `# help:`) and recipes from `# recipe.de:`, read by
  the `hs` wrapper and recipe.sh. Never translated: the interface's machine-readable output (lists, `--info`,
  `layout:`/`state:` lines, plan prefixes `Plan`/`Command`/`Note:`/`ALL DATA`/`Dry run`/`Current array`),
  push messages and health-check problems (by decision), commands and options. tests/i18n.sh checks the
  catalog against the core scripts (listed in its CORE variable: add a script there when you translate it).
  Also translated: unifi, share-cache, monitor, notify (usage and dry-run only; push messages and journal lines never), cs, new-ct and every recipe (`recipes/_lib` plus each recipe's messages: `in_ct`/`setting` titles and questions are looked up, texts with values use `t`). Recipe box bodies are written line by line with `$(say ...)`/`$(t ...)`; a backslash value (`\HOST\share`, `HOME\<user>`) goes into a variable BEFORE the heredoc, because backslashes inside `$(...)` in a heredoc are halved twice. `ask` strips a trailing `:` before the lookup, so catalog keys of questions have no colon. tests/i18n.sh also reads `in_ct`, `_tr` and `setting KEY` texts; run it on the server (`nix-shell -p python3 --run "bash tests/i18n.sh"`): on Windows Python writes CRLF into its key list and every key misses.
  Table headers for people are printed with `thead 'A' 'B'` (lib/ui.sh: every cell looked up in the catalog; tests/i18n.sh's extractor reads the quoted arguments), never with a raw `printf` header; state words in table cells go through `$(_tr '...')`; the `table` component colours the German status words too (erledigt, offen, läuft, fehlgeschlagen, nie ...). Uptime is printed language-neutral (`1 d 2 h 3 min`) in motd and monitor.

- Consistency sweep of the user commands (2026-10-05, docs/CLI-DESIGN.md "Who gets which form"): user commands print every line a person reads through the components (indent 2/4/6, no raw echo/printf, no `column -t`), every table has its `thead`, status-type commands start with `status_line "Label" "Value" ok|warn|bad` (`  Problems: None ✓`: health, unlock --status, doctor per section, secrets, cleanup, smoke, ports, ssh-key list, first-run, migrate, ct list, ct update-all), and `trail` (stdin, indent 6, dimmed) is the component for journals and tool output. `hs sys ...` rows are plain (lib/hs.sh sets HS_PLAIN=1) and tools (interface reads, timers, homeserver-cli) call only `hs sys ...` rows with `HS_CALLER=cli|ui|timer|job|test`: `hs sys unlock stdin`, `hs sys motd status` (the wrapper lets `sys motd` through without root). Left plain on purpose: motd (parsed by the interface and homeserver-cli), `notify --dry-run`, `config get`, report (file), every `--list`/`--state`/plan line. The `cancelled` answer of the guided dialogues is `fail "cancelled"` (✗ cancelled, exit 1). `hs system gc|rollback` run their long step under `spin`, so a test stub for nix-collect-garbage/nixos-rebuild must append its call to a log file (stdout of a successful step is not shown). Recipes print only through ui.sh via _lib.sh; facts in a recipe use `kv`, the closing text `box`. `unifi.sh` set-ip/clear-ip refusals and API errors go to stderr through `fail`/`warn`; its stdout for `used`, `reserved` and the dry-run lines stays machine-readable. Bare lists (manage-ct, manage-users, manage-shares) use `thead` + `table`; `sync-shares.sh` prints one table at the end.
  Storage commands (same sweep): `backup status` is `status_line` + `table` + `kv`; `die()` in backup.sh and temp-disk.sh is `fail "$@" >&2`; `backup init` confirms with `confirm_name <disk>` (`HS_BACKUP_YES` still skips it). `kv` takes `KV_WIDTH=N` for longer labels (disk-health details use 22). Lists that scripts also read (`hs snapshots list`, `hs share <share> snapshots`) print table + status_line only on a terminal (`-t 1`, no `HS_CALLER`) and the tab lines otherwise. `share-cache status` is a table; its "On the SSD pool: " note is still parsed by the Overview tile, and the mount `--dry-run` block of `temp-disk.sh` is parsed by the Disks tab: neither may change. `cache-mover.sh` uses `lib/ui.sh` (in CORE); `bulk-mount.sh` stays raw journal output on purpose. Trailing program output (`zpool status`, `df`) is indented 6, restic lists 2.
  The interface (hs-ui) speaks the server language too: pkgs/hs-pool/src/i18n.rs reads `HS_LANG`, else /etc/hs/language (`de`, anything else English; knob `HS_LANGUAGE_FILE`), and `tr`/`trf` look the English text up in the compiled-in German table src/i18n_de.rs (no entry = English). Names from the system, key letters, `hs ...` commands and script output are never translated, `Tab::title()` stays English (`--tab` matches it; the tab bar translates it), tests run in English unless one forces German with `i18n::german(|| ...)`. A new text goes in `tr(...)` and gets a row in i18n_de.rs (a test checks duplicate keys and `{}` counts).

- Command registry (phase 0 of docs/COMMANDS-DESIGN.md): `scripts/lib/registry.tsv` (kind user|sys,
  path words, script, fixed args, help, help.de; `<share>`/`<pool>`/`<ct>`/`<disk>` = values) is the one list
  of commands. The Nix `hs` wrapper only opens the interface and escalates to root; `scripts/lib/hs.sh`
  looks up the longest matching path, runs the script and prints `hs help [--all]`; `hs help <words>` (help_for) explains one command or a group offline: the
  registry help plus the comment block under `# args:` in the script (pass 1 reads every word as a command word, pass 2 lets one
  be a value: `help share rename` vs `help share docs`). `hs sys <area> <verb>`
  = machine-readable modes of the scripts (today's `--list`, `--state`...); a person at a terminal is
  warned and asked unless `HS_CALLER` is set (ui, timer, test). `hs sys registry` / `hs sys complete
  <words>` feed the zsh/bash completion (unprivileged lookups, cached 30 s in /run/hs/complete). A new
  script needs a row (tests/commands.sh). Old command names keep working until the wizards replace them.

- Pool commands: `hs pool <pool> [add|replace|remove|convert]` are registry rows over manage-pool.sh (`--replace`,
  `--remove`, `--convert <member>`, `--fs`, `--encrypt`, `--mode detach|vdev`, `--yes`). ZFS remove: a mirror of 3+ disks
  = `zpool detach`; of 2 = asked (detach leaves the other disk alone, with a warning; or `zpool remove` of the whole
  mirror after a free-space check with 10 % margin); the only vdev is refused. `--convert` (snapraid data disk) moves
  the files to the other disks, formats again and records the disk in /var/lib/hs/removals like remove. `--convert --discard`
  (web: checkbox in Convert a disk) skips the move and the free-space check: the disk leaves /bulk (`discard_disk`), is unmounted
  and formatted, its files are erased; added because convert moved hidden files (data-06/07: 0.08 TB the file manager did not
  show) into the pool. Not run on hardware yet. tests/zfs-plan.sh
  checks the ZFS decisions against a fake `zpool` (CI); tests/zfs-vm.sh runs the real commands in a throwaway Incus VM
  (`bash tests/zfs-vm.sh` on the server as adminuser; not in CI, needs KVM + internet).

- Phase 2 commands (rows in registry.tsv, `{1}`/`{rest}` in the fixed-args field = template, e.g. `--test {rest} {1}`):
  `hs disk list|<disk> health|test|results|temp [mount|copy|eject]|replace`, `hs share add|repair|<share> perm|show|cache|rename`.
  New guided scripts: share-perm.sh (names to SIDs via manage-shares.sh --principals/--acl/--set; `HS_MANAGE_SHARES`
  stand-in for tests) and disk-replace.sh (finds the member that is not ONLINE, asks for the new disk, runs
  manage-pool.sh --replace; `HS_MANAGE_POOL` stand-in). tests/guided.sh covers both and the templates.

- Phase 3 commands (registry rows over manage-ct.sh / manage-users.sh; a fixed-args token may hold a value, `ip={rest}`):
  `hs ct list|add|add-community|<ct> start|stop|restart|remove|set|ip|snapshot|snapshots|restore|update|storage [add|remove]|shell|exec|logs|console`,
  `hs user list|add|flush|<user> show|passwd|lock|unlock|remove|join <group>|leave <group>`, `hs group list|add|<group> show|remove`.
  New small scripts: ct-access.sh (`HS_INCUS` stand-in) and users-show.sh (`HS_MANAGE_USERS` stand-in). Completion knows
  `<user>`/`<group>` (wbinfo) next to `<share>`/`<pool>`/`<ct>`/`<disk>`. Not changed: manage-ct.sh, manage-users.sh.

- Phase 4/5 commands: `hs config list|get|set` (config.sh, whitelist language/gpu/notifyUrl/metrics/backupNewShares, copy in
  /var/lib/hs/machine.toml.before-config, `HS_MACHINE_FILE`), `hs system info|update|rebuild|rollback|gc`, `hs net setup|check|ip <ct> [set|clear]`
  (net-ip.sh: pinned MAC -> unifi.sh), `hs job list|running|log|follow|stop`, `hs health [test]` (health.sh: each problem with its
  fix command), `hs report`, `hs migrate [--status|--step|--yes|--reset]` (resumable, state /var/lib/hs/migrate.state, calls the
  registry commands; `HS_BIN` stand-in), `hs first-run`, plus backup rows for completion. Registry flag `legacy:<new command>` =
  old name: hidden from `hs help`, still works, prints a tip on a terminal (`HS_CALLER` set = silent); the old names are NOT
  removed because the Rust interface and the timers still call them. German cheat sheet: docs/Befehle.md. tests/phase4.sh.

- Guided dialogues (registry flag `guided`, the contract of the interface keys in docs/COMMANDS-DESIGN.md section 12): ct-guided.sh
  (`hs ct add`, `<ct> edit|snapshot|storage|ip`; executes manage-ct.sh), user-guided.sh (`hs user add`, `<user> lock|groups`,
  `hs group add`; executes manage-users.sh, the password is still asked by samba-tool) and share-restore.sh (`hs share <share>
  restore` -> backup.sh restore into the share `restored`). Each runs bare and asks what is missing; every answer is also an option
  (`--yes` skips the confirmation, no terminal without `--yes` = refuses). Old CLI forms keep working (`hs ct add web --docker`).
  Stand-ins: HS_MANAGE_CT, HS_MANAGE_USERS, HS_MANAGE_SHARES, HS_NET_IP, HS_INCUS, HS_BACKUP, HS_CREATE_SHARE; HS_GUIDED_TTY=1 = "there
  is a terminal" (tests feed answers on stdin). tests/dialogues.sh.

- Round of 2026-10-05 (tracks A-F, docs/PLAN-next.md; none of it run on the real server yet):
  * `hs sys health next` (health.sh next): PROBLEM<TAB>NEXT per problem, no header, exit 0, empty when none; a command named in the
    problem line wins over the keyword mapping. sys rows with the name after the verb (`sys pool info|members <pool>`, `sys shares acl
    <share>`, `sys ct storage|users|snapshots <ct>`) are `{1} --flag` templates (the old rows stay). doctor.sh skips the domain-trust check
    without root (`HS_DOCTOR_UID`); `system info` reads /proc/uptime (`HS_PROC_UPTIME`). Messages use the new command names.
  * The problem panel (main.rs `with_next`) appends `(hs ...)` from `hs sys health next` to problem lines that name no command, so `f`/enter
    can run it. The tabs still read the scripts directly (`scripts/x.sh --flag`), not `hs sys ...` (decided: no gain).
  * Guided snapshots: share-snap-guided.sh = `hs share <share> snapshot|rollback|auto` (rows `guided`, executes share-snap.sh and
    snapshots-auto.sh, stand-ins HS_SHARE_SNAP / HS_SNAPSHOTS_AUTO; no terminal and no --yes = refuses; the rollback warning stays in
    share-snap.sh). Shares tab keys `S` snapshot, `G` rollback, `A` auto; Overview `C` = `hs cleanup` (report only on purpose: every finding
    names its own fix command that asks for itself).
  * `hs ports` (ports.sh, read only): `ss` on the host and in every running instance, each listener expected|admin|unexpected (lists in
    the script, extended by /var/lib/hs/ports-expected and ports-admin); reads Zoraxy's `conf/proxy/*.config` through `incus exec zoraxy`
    and WARNs (exit 1) when an admin UI is a target (pelican-panel only info); cannot see the default site, path rules, other config
    locations, a stopped Zoraxy (live-connection fallback, column source). The JSON field names are from memory: check on the server.
    `hs ct update-all` (ct-update-all.sh): every running container (VMs with --include-vms) snapshot + `manage-ct.sh <ct> --update` under
    spin, continues after a failure, table plus restore hints, offers a background job; not flagged `long` on purpose.
  * `hs help --search <words>` (lib/hs.sh `search()`): registry (path + help in HS_LANG/etc language) and docs/*.md. `hs update --preview`
    (update-preview.sh): only `git fetch`; HEAD..@{u}, diffstat, machine-sync --list, dry build of the upstream tree (root:
    dry-activate, else nix-build --dry-run); knobs HS_REPO, HS_MACHINE_FILE, HS_PREVIEW_AS_ROOT. `hs ssh-key list|add|remove` (ssh-key.sh):
    rewrites `sshKeys = [ ... ]` in machine.toml (copy in /var/lib/hs/machine.toml.before-ssh-key, parse check), remove refuses the last
    key and the key of the current session (HS_SSH_CURRENT_FP stand-in); bare add/remove ask.
  * Design language of every user command: docs/CLI-DESIGN.md (the look of `hs update`; components in lib/ui.sh: step ok note warn fail spin
    ask confirm choose menu choose_multi kv danger confirm_name table box). manage-pool.sh asks with `menu_pick`/`disk_pick` (ui components;
    whiptail only for `--plain`, the installer) and confirms with `confirm_name`. New commands use these, never their own colours/boxes.
  * manage-pool plans and summaries (docs/CLI-DESIGN.md): helpers `phead pl plt pcmd pplan pnote pwarn pdanger pdry pdone` in manage-pool.sh
    print the old lines unchanged unless `$ui = gum` (then a step heading without `Plan: `, indented steps, `kv Command`, `danger`, `warn` notes,
    closing `ok`; "Current array" = heading + kv rows). The interface parses the plain text (ui::run is never a terminal), so plain output stays
    BYTE FOR BYTE: tests/pool-look.sh compares 14 dry-run plans (fake zpool/lsblk/df from tests/lib-poolfakes.sh, no root) with
    tests/pool-look/*.out; re-record with `HS_LOOK_RECORD=1 bash tests/pool-look.sh` only when a plan text changes on purpose and change the Rust
    parser in the same go. `HS_BULK_TYPE_FILE` = stand-in for /etc/hs/bulk-type. `hs pool <pool> replace|remove|convert` run bare: a person at a
    terminal (`[ -t 0 ] && [ -t 1 ]` or HS_GUIDED_TTY=1, HS_CALLER unset) is asked which member with `menu` over `--members`, replace then asks the
    free disk unless `--disks`; no terminal and no member = the usage line; the four rows `pool <pool> add|replace|remove|convert` are `guided`
    (tests/pool-bare.sh feeds answers). Question order for disks to format: encrypt?, filesystem, passphrase, then the plan; a NEW ZFS pool is
    asked about encryption; `--convert` on a ZFS pool is refused.
  * manage-pool.sh declares `steps N` per path (replace/remove/convert and ZFS create/add: 1 heading, the plan; SnapRAID add/parity/adopt: 2, "Current array" and the plan; the job offer prints no heading), so with gum the headings are a tree (├ └) while plain output stays `── Title ──` byte for byte (tests/pool-look.sh, 25 ok). `first-run.sh` reads restic-password and notify-url under `${HS_STATE_DIR:-/var/lib/hs}`, so tests/phase4.sh no longer depends on the host's backup disk.
  * gum for the last scripts (track E): manage-shares.sh, create-share.sh, recipe.sh, mac.sh use lib/ui.sh like manage-ct.sh.
    Unchanged on purpose: `--list`, `--principals`, `<share> --acl`, the plan of `--set`/`--rename --dry-run`, the share-sizes file
    of `--measure`, every Samba/ZFS/Incus call (tests/shares-ui.sh asserts them literally, stand-ins in tests/lib-standins.sh).
    Errors arrive as "  ✗ text", final lines as "  ✓ text". `--measure` shows a spinner on a terminal only. `recipe.sh` without
    a name picks with `choose` then `confirm` (no = --dry-run); an unknown name exits 1. `hs job follow [<unit>]` (jobs.sh):
    header, journal as it arrives, closing line ("✓ Finished successfully (exit status 0) after 2:05" or "✗ Failed: ..."), exit
    status of the job, Ctrl-C only stops watching, test knob HS_FOLLOW_EVERY.
  * New tests (no root, in ci.yml): jobs, doctor, system, shares-read, ct-read, disk-list, net, monitor (the last four need jq and
    have only been read, not run, on the Windows workstation), ports, ct-update-all, help-search, ssh-key, update-preview, progress.

- `hs smoke` (scripts/smoke.sh, root): 1) which of the programs the scripts call (incus, zpool, smartctl, restic, samba-tool, ...) are not
  installed, with the scripts that use them; 2) a fixed list of read-only commands (ct list, disk list, user list, doctor, ...) run with a
  time limit; a non-allowed exit code, a timeout or `command not found`/`syntax error` in the output is a failure; probes whose command
  is not in the registry of this version are skipped. `--list` is tab separated, exit 1 on any failure. Add a probe when a command is read-only
  and should work on every server. tests/smoke.sh (fake dispatcher, PATH without the tools).

- Login message: `hs motd` (scripts/motd.sh, runs as the caller, no root: the wrapper lets it through like `help`) prints three lines from
  health.state (number of problem keys), backup.state (last_ok/status) and uptime/df; configuration.nix runs it from the zsh/bash
  login hook when `$SSH_TTY` is set. `loginMessage = false;` (-> /etc/hs/login-message) silences it; `--force` ignores that. tests/motd.sh.
- 2026-10-29 DNS: `hs dns sync` and `hs sys dns plan|start` (dns-change.sh) are removed; local names come only from the gateway
  (`<service>.<siteName>.<domain>`). `hs dns list` / `sys dns list` stay (services.sh reads `raw` for explicit records that shadow the
  wildcard). `hs dns clean` removes what the old sync left (names `<siteName>`, `<x>.<siteName>`, never `*`; plan first, --yes, --dry-run).

## Recipes and apps

- 2026-10-29: the Homepage recipe (packages/homepage, providers/dashboard/homepage.sh) was removed; the dashboard is built into the web interface
  (`dashboard = web`, `/api/board`, web/src/dashboard/). `homepage` left ADMIN_TARGETS and ports.sh with it. `hs update` migrates the setting
  (`config.sh migrate-settings`), `hs services declare-known` describes containers the old known() table covered (one release), `hs cleanup`
  reports what the old recipe left.

- Every recipe is a bash script built from the helpers in scripts/recipes/_lib.sh
  (`ensure_container`, `fixed_address`, `wait_internet`, `step`, `spin`, `in_ct`, `ok`/`note`/
  `warn`/`fail`, `box`), so all of them look the same and use gum; write new ones the same way
  and never print raw command output. Bash was kept over a YAML format on purpose: recipes
  need conditions ("installed already?", "keep the password") that a list of steps can't say.
  Preferences: at first setup a recipe asks (default in brackets, enter keeps it) for the
  network if there are several VLAN profiles, the memory limit, the port of the web page
  (default 80: every container has its own address; `port_setting <what> <legacy port>`),
  the fixed address (re-asked while UniFi refuses it) and its own values via `setting KEY
  question default legacy pattern`. Answers live in /var/lib/hs/recipe-<ct>.conf, so a re-run
  asks nothing; `--ask` asks again; RECIPE_<KEY> overrides; without a terminal the defaults
  apply. A container that existed before these questions keeps its legacy value (Grafana
  3000, Uptime Kuma 3001, Immich 2283, Jellyfin 8096). `$(web)` is the page's URL;
  `low_ports` lets non-root programs bind below 1024 (sysctl in the container). Under
  `set -euo pipefail` a `$(sed ... missing-file | tail)` kills the script: add `|| true`.
  Beyond preferences, recipes ask only for what nobody else can know (cloudflared: the tunnel token via
  `ask_secret`, piped straight into the container; domain: its name, and passwords typed
  into samba-tool / net on the terminal). `fixed_address <name> <first> <last>` takes the
  address from the range of the plan below. `domain` is resumable: VM + provision, then it
  stops until the router resolves the domain, then machine.toml adDomain + rebuild + join.
  `immich` runs the official docker-compose in a Docker container: photos on
  /bulk/sensitive/immich (mounted at /mnt/immich), database on the container's own disk;
  test knob RECIPE_SKIP_STORAGE=1. Optional preference GPU (asked only when Incus reports an NVIDIA
  card, default yes; a container from before keeps no until `--ask`; RECIPE_GPU=yes|no): the card
  goes in with `nvidia_gpu`, then `nvidia_docker` (_lib.sh) installs the NVIDIA container toolkit in
  CDI mode (the legacy mode fails in Incus on the cgroup/bpf check and on the missing
  /proc/driver/nvidia/gpus; unit hs-nvidia-cdi.service regenerates /etc/cdi/nvidia.yaml at every
  boot) and docker-compose.override.yml (rewritten at every run: port, plus with GPU the `-cuda`
  machine-learning image extending hwaccel.ml.yml `cuda` and immich-server extending
  hwaccel.transcoding.yml `nvenc`) turns it on; any GPU failure = warning and the CPU path. NVENC
  also needs Administration -> Settings -> Video Transcoding -> Hardware Acceleration -> NVENC in
  Immich. Test knob RECIPE_SKIP_PULL=1. `jellyfin`: package install, share "media"
  (movies/series/music) mounted read-only at /media with the jellyfin user mapped (`--as`).

- Converting films for Jellyfin (`hs recipe tdarr`, docs/Filme umwandeln mit Tdarr.md, plugin tested against real ffmpeg by tests/tdarr-plugin.sh, Tdarr itself NOT run yet): container `tdarr` (Docker, ghcr.io/haveagitgat/tdarr, server + internal node), the share `media` mounted READ-WRITE at /media with a user `tdarr` mapped 1:1 (`--as`); Jellyfin still mounts it read-only. The local classic plugin `scripts/recipes/files/Tdarr_Plugin_hs_Jellyfin_Friendly.js` (pushed into server/Tdarr/Plugins/Local, or Local/Classic if that exists) adds an AC3 track first and default next to TrueHD/DTS-only languages, copies the video unless it is a legacy format (then H.264, NVENC with the card), remuxes odd containers to mkv, and before changing a file makes a HARD LINK of the original under /media/_tdarr-originals (no link = file left alone; the recipe tests that links work across folders of the share). Libraries, plugin stack and the 01:00-06:00 schedule are set by hand in Tdarr's page (no API calls from the recipe: the schema was not verified). Tdarr's page has no login: never a Zoraxy rule. Open points: the plugin folder name and `addAac` (needed for Chrome/Firefox) are unverified.

- Sharing a folder with another homeserver (`hs remote`, scripts/remote.sh, docs/Server-gegenseitig-teilen.md, tests/remote.sh; not run on the real server yet): NOT a pool member. `offer <share> --peer <name>` makes the domain user `remote-<name>` (random password, shown once; `manage-users.sh --add --stdin`) with READ on that one share (`share-perm.sh`) and records it in /var/lib/hs/remote-offers; `add <peer> <host> <share> --user ... --domain ...` stores the password in the vault (`secret_prepare`, `remote-<peer>.cred`), records /var/lib/hs/remote-mounts and mounts `//host/share` read-only (SMB 3, soft, 0444/0555 so any container uid reads) at /mnt/remote/<peer>/<share>; timer `hs-remote-mount` (every 2 min, `remote.sh mount-all`) retries and always exits 0, so an absent peer blocks nothing; `attach <peer> <ct>` adds a read-only disk device on /mnt/remote/<peer> with `propagation=rslave` (a later mount shows up without a restart). Never in /bulk, parity, backup or the share list; Tdarr/arr never get it. No hs-ui part yet (decided: later). Test knobs: HS_REMOTE_ROOT, HS_MANAGE_USERS, HS_SHARE_PERM, HS_MOUNT_CMD, HS_UMOUNT, HS_MOUNTPOINT, HS_INCUS, HS_DOMAIN_SHORT, HS_HOST_NAME. Not translated yet (tests/i18n.sh CORE does not list it).

- Films and series from Usenet (2026-10-10, docs/Filme und Serien automatisch laden.md, none of it run on the server; tests/media-recipes.sh): three recipes, each Docker in its own container (.20-.29), all seeing the share `media` at the SAME path `/media` (mapped users `arr` / `sabnzbd`; the helper `media_storage` in scripts/recipes/_media.sh tests a real hard link, because a finished download is imported by hard link, not copied). `arr` = Radarr 7878, Sonarr 8989, Prowlarr 9696, Bazarr 6767, optional Maintainerr 6246 (no rules, deletes nothing) and Recyclarr as a compose profile `tools` (run by hand, the TRaSH German templates are chosen by the user); `sabnzbd` = SABnzbd (unfinished in /var/tmp/sab-incomplete inside the container, finished in /media/downloads/usenet/complete, set once through its API); `seerr` = Seerr (successor of Jellyseerr/Overseerr, Jellyfin and Plex, no share). The news provider and indexer are typed by the user, API keys between the apps are wired by hand. The apps get a push topic of their own (`media_ntfy`, /var/lib/hs/media-ntfy, same server as notifyUrl, never the alarm topic), and the containers are put in the backup (`media_backup`: `hs backup ct <name> on` plus an optional dump command in /var/lib/hs/backup-dump/<ct>, a sqlite `.backup` script in the container). Rule for all recipes from now on: the closing text holds only the clicks that cannot wait and ends with `$(docs_hint <guide slug>)` (the guide's address when the docs container exists, else "hs recipe docs"); the rest goes into the guide (TODO.md lists the recipes still to shorten).

- Duplicate films and the new card services (2026-10-10, not run on the server yet; tests/dedupe.sh): Maintainerr acts on whole films, so "delete the FullHD file when a 4K file is in the same folder" is NOT a Maintainerr rule. `arr` (setting DEDUPE, DEDUPE_DAYS) installs ffprobe + python in the container and the timer `hs-arr-dedupe` (03:30, user arr, scripts/recipes/files/hs-arr-dedupe.py): per film folder under /media/movies the file with the strictly lower height goes, announced first, deleted after the grace period if the better file is still there, then Radarr RescanMovie (best effort); veto = `.keep-both` in the folder; state /opt/arr/dedupe/pending.json. Only the local share, never the remote one. `files/hs-media-notify.py` is the one sender (ntfy + Matrix hook) of these helpers and SABnzbd's notification script; config JSON `hs-media-notify.json` written by `media_notify_conf` (_media.sh; the matrix-hook recipe re-runs it for arr and sabnzbd). Matrix payload = `{"hsService": "maintainerr"|"sabnzbd", event, event_icon, title, sub, fields, footer}` (specs.py `_hs`, palettes green / red in card.py, names "Maintainerr (Script)" and "Downloadarr" (the key stays `sabnzbd`; the bot accepts `downloadarr` in mute/unmute); mute/test know both). sabnzbd.sh sets the notification script through the API once and checks sabnzbd.ini: the `nscript_*` names are from memory.

- Game streaming (2026-10-10, docs/Spiele-streamen-mit-Sunshine.md; the server container is PARKED, the recipe exits unless RECIPE_FORCE=1: on the server josh5/steam-headless `latest` (v2) ends in `/sbin/init` (systemd as PID 1) and exits 255 in Docker inside the unprivileged Incus container, its init also fails on `chmod /dev/fuse` (nobody-owned there; dropping the device fixes only that), the v1 tag `debian-1.0.3` runs but Xorg hangs probing the iGPU's /dev/dri/card1 that has no node in the container; the only reports of Sunshine+NVENC in LXC are privileged containers with hand-made udev/sys remount (braindeadx1/sunshine-lxc-proxmox), another Incus attempt (Mstaaravin) gave up and says use a VM. Not tried: a VM with the RTX 4060 passed through (VFIO; Jellyfin/Immich/Tdarr would lose the card). Never put a `raw.lxc` `lxc.cgroup2.devices.allow` line on an unprivileged container: LXC then denies every unlisted device and the container does not boot). Tested only: tests/sunshine.sh; Sunshine streams the machine that renders, so there is no "PC as a GPU node". `hs recipe sunshine` = container `sunshine` (.30-.39, Docker, josh5/steam-headless: Xorg, Steam, Sunshine on the host's RTX 4060 via `nvidia_gpu` + `nvidia_docker`; `/dev/uinput` as unix-char and `/dev/input` as disk device (NO raw.lxc devices.allow: any such line makes LXC deny every unlisted device, even /dev/null, and the container does not boot); configuration.nix loads `uinput` and opens virtual input event nodes with a udev rule; login in /var/lib/hs/sunshine-admin, vault-aware). The home PC runs Sunshine itself; `hs pc add|list|remove|wake [--wait]` (scripts/pc.sh, /var/lib/hs/pcs, magic packet from the server with python3, HS_WOL_CMD stand-in) only remembers and wakes it. Admin pages 47990/8083: never a Zoraxy rule (ports.sh knows them). Moonlight on the TV adds hosts by address (no mDNS across VLANs). Translated (i18n CORE: recipes/sunshine, pc).

- Matrix messages from the film apps (2026-10-10, not run on the server yet; `hs recipe matrix-hook`, tests/matrix-hook.sh against tests/fake-matrix.py, tests/matrix-card-smoke.py): in addition to ntfy, never instead of it (Synapse is down while the storage is locked, so the alarms stay on ntfy). The recipe installs scripts/recipes/files/hs-matrix-hook.py and matrix-card/ into the container `synapse` under /usr/local/lib/hs-matrix-hook as the service `hs-matrix-hook` (user hs-hook, config /etc/hs-matrix-hook.json, rooms.json and posters/ in /var/lib/hs-matrix-hook), plus python3-pil and fonts-dejavu-core. Radarr, Sonarr and Seerr send a Webhook to `http://<synapse>:8090/hook/<secret>/<room>`; the path is the room (made on first use by the bot user `hs-bot`, the owner `@admin:<server>` is invited, not encrypted). The bot, not the apps, holds the credentials (it logs in with the password and again on a 401); secret and password are in /var/lib/hs/matrix-hook (vault-aware via secret_prepare). Every event is a CARD (29 variants of the Claude Design "Arr Notification Cards", Nocturne look): matrix-card/specs.py maps a payload to a spec (field names from the Radarr/Sonarr source, Notifications/Webhook/*.cs, and Seerr's default JSON payload; missing fields are left out), matrix-card/card.py (Pillow only) draws it at 2x = 1800x600 PNG with a fresh halftone background (port of the design's halftone.js; the colours depend on the service, `PALETTES` in card.py: Sonarr = the design's indigo, Radarr yellow, Seerr purple, dots + glow + the icon panel of health/update cards; text colours stay), Inter + Phosphor fonts vendored in matrix-card/fonts (drawn one weight up and icons twice, to match the browser's look; the mono footer uses DejaVu Sans Mono, which Menlo derives from), the poster comes from movie/series `images[].remoteUrl` (TMDB /original/ becomes /w342/) or Seerr's `image`, cached in posters/. The card is uploaded to the media repository and sent as `m.image` (w 900, h 300, alt text = the markdown version in `body`, no `filename`, so no caption). If Pillow is missing, `cards` is false in the config, or drawing fails, the same spec goes out as markdown converted to `formatted_body` HTML (`m.text`, because Element silences `m.notice`). `GET /healthz` says whether cards are on. CHAT COMMANDS (matrix-card/bot.py, a /sync long-poll thread in the hook; pure parsing is tested by tests/matrix-chat-test.py): typed in the room "Homeserver bot" (`_commands` in rooms.json: the bot makes it at the start, `is_direct`, unencrypted, the owner is invited; a DM the owner starts in Element would be E2EE and unreadable for the bot) or in a managed room; the message rooms are READ-ONLY for the owner (power levels: bot 100, events_default 100, owner 50 so they can still redact and react, `m.reaction` 0; made at room creation and applied to older rooms at the start by `ensure_read_only`; config `read_only: false` turns it off); the owner's Matrix ID only, nothing from before the start; a command that needs a room takes its name first (`clear media to 7d`, `test media`), else the room typed in, in the bot room `media`; `help`/`?`, `clear [from T] [to T]` (T = date, date time, `7d`/`12h`, today, yesterday; a date alone is the day's start for from and its end for to; it counts the messages through /messages, asks for `yes` within `confirm_seconds` (60), then REDACTS them one by one, waiting out 429s, and also redacts the command, the question and the answer; no purge, hs-bot is no server admin), `status`, `test` (one Test card per service, ignores mutes), `mute <svc|all> [dur]` / `unmute` (mutes.json in the state dir, dropped events are not queued). The recipe lifts hs-bot's rate limit with the admin login of /var/lib/hs/synapse-admin (`override_ratelimit`), best effort. Rooms must stay unencrypted. `{"text": "markdown"}` posts plain text. Other events answer 200 and are dropped. Never a Zoraxy rule. `python3 tests/matrix-card-smoke.py scripts/recipes/files/matrix-card sheet.png <design PNG folder> 01,09` draws a contact sheet next to the design's PNGs.

- Login for public services (`hs recipe authentik`, docs/Anmeldung-Authentik.md, not run on the server yet): container `authentik` (Docker, official compose, .20-.29, 2 GB), LDAP source = AD via dc1 for the owner, local Authentik users for friends. Pelican signs in by OIDC, NOT by forward-auth in front of the panel (Wings calls /api/remote without a browser). Only the login host gets a Zoraxy rule; admin UIs stay on local DNS names (dc1) + Tailscale, no rule. The recipe makes no Zoraxy/LDAP/OIDC settings itself (prints the values).

- Documentation site (`hs recipe docs`, scripts/docs-build.sh, tests/docs.sh): container `docs` (256 MB, lighttpd, fixed address
  (Replaced 2026-10-23: no container and no Docsify any more; `hs docs build` writes Markdown and index.json for the Docs page of the web interface, capabilities/docs/NOTES.md. The text below is history.)
  .20-.29, no Zoraxy rule) serves /var/lib/hs/docs-site read-only (disk device `site` at /var/www/html). No build tool in the
  container: `hs docs build` runs on the HOST and writes plain Markdown plus one index.html; Docsify (4.13.1: docsify.min.js,
  themes vue/dark with the Google font @import stripped, search plugin) is fetched once into docs-site/vendor and kept across
  builds, without it index.html points to the jsdelivr CDN (warning). Layout: /de/ = every docs/*.md (German guides, slugged file
  names) + befehle-liste.md, /en/ = COMMANDS-DESIGN.md and PLAN-*.md + commands.md; both command pages are generated from
  registry.tsv (user rows grouped by first word, legacy rows as "old names", sys rows last; help in the page's language, tags
  escaped because Docsify would swallow `<share>`). The sidebar is a tree from `docs/categories.tsv` (lang, group, file; `@commands` = the generated page; docs/README.md is the same index for GitHub and is not a page): a new docs/*.md must be added to both, else it lands under "Weitere" and tests/docs.sh fails. A new docs/*.md shows up by itself; a new English-only document must be named
  PLAN-*.md or added to the case in docs-build.sh. rebuild.sh calls the build when docs-site exists. Test knobs: HS_DOCS_OUT,
  HS_DOCS_NO_FETCH=1, HS_DOCS_VENDOR_URL (file:// works), HS_INCUS, HS_STATE_DIR.

- `hs recipe <name>` runs scripts/recipes/<name>.sh: idempotent, no questions. `ntfy` writes
  /var/lib/hs/notify-url (wins over machine.toml notifyUrl). `hs unifi` keeps router address
  and API key in /var/lib/hs/unifi (root only, never in the repo or machine.toml) and uses the
  legacy endpoints under /proxy/network/api/s/default/ (rest/networkconf, rest/user, stat/sta)
  with the X-API-KEY header. In loops that read stdin, give `incus exec` `</dev/null`.

- Services describe their paths, auth and headers (phase 1 of .work/services-paths, 2026-10-29, not tested on hardware yet): descriptor keys `blocked_paths`, `auth` (authentik), `auth_skip`, `request_headers`, `response_headers`, `admin`, `cleared` (offers a person switched off); recipes say them with `service_path|service_auth|service_header` (api level 2); plan rows `manual` for what the provider lacks (`features` in `info`); import turns dead-end paths into `blocked_paths` and the outpost path into `auth`. Details: capabilities/reverse-proxy/NOTES.md. ServiceForm has the fields. Still open: Zoraxy headers, phases 2 and 3 (Traefik public).

- Variant `traefik-public` (phase 2, 2026-10-30, not tested on hardware yet): host files `pub-<host>.yml` written whole by `ensure-host` on the entrypoint `public-tunnel` (`gatewayTunnelPort`, firewall only from `gatewayTunnelFrom`), `hs-deny` (403) and `hs-null` in the base file, per-service login and headers, `provider specs` for change detection; per-route ensure/remove refuse. A never-public service with a pub route only warns. Open: passthrough overlap (extensions repo), https-only backends. Details: capabilities/reverse-proxy/NOTES.md, capabilities/gateway/guide.md.

## Monitoring and status

- Event log (2026-11-04, ADR 0005 rules 2 to 4, not run on the server): the state.db table `events` has `source`, `level`, `payload`, `v` (migrated in `open_rw`, user_version 2); `time` stays epoch seconds. `state-db.py emit <source>.<kind> <subject> [text] [--level L] [--payload JSON]` is the one writer (`hs event emit`, `event_emit` in scripts/lib/event.sh, best effort, rc 0); retention in `trim_events` (newest 5000, 90 days; tests HS_EVENT_KEEP / HS_EVENT_DAYS). Reader `event-list` (`hs event list`, `hs sys event list`). Kinds are registered in scripts/lib/event-kinds.tsv, tests/event-log.sh fails on an unregistered one. `events` / `events-json` are unchanged.
- Package events (2026-11-06, #313, not run on the server): a package declares `[[events]]` in package.toml; `hs pkg` (pkg_repo.py install/remove) writes /var/lib/hs/pkg-events/<package>.tsv via scripts/lib/pkg_events.py (10 columns, validated by pkg.py validate/repo-check and refused on install). Readers: state-db.py kind_level, event-notify.py (rules order: notify-rules.d, packages by name, core file; spool allowlist = packages with a declaration; label/icon filled from it). The media helper's events moved to the transition copy scripts/lib/pkg-events/ (an installed file replaces it whole). API level 7. docs/events.md has a generated package table (events-doc-gen.py --pkg-dir).
- Second event writer in Rust (2026-11-27, hobnix/core#1336, not run on the server): `hobnix event-emit` (rust/hobnix-core `db.rs`, `events.rs`, `events/kinds.rs`, `events/payload.rs`); nothing calls it, `state-db.py emit` stays the writer, Python owns the schema. Open rules follow `check_may_write` (#1352), plus: a `user_version` below 2 is refused (Python migrates), WAL is required and never set, no table is made. rusqlite links the system SQLite (not `bundled`, so Python and Rust use one library) and refuses one with the WAL-reset bug, so rust/ is built and tested in scripts/dev/rust-shell.nix (pin: 3.53.3). The Nix build (pkgs/hobnix.nix) runs `cargo test` but skips the test of the linked SQLite (`checkFlags`), so a server whose nixpkgs has an older SQLite still builds and the writer refuses at runtime; the CI job `rust` runs that test against the pin. The payload has its own JSON reader and writer (serde_json differs on non-ASCII, big integers, lone surrogates, floats); a float halfway between two shortest forms takes the even digit, as `repr` does (Rust's `{:e}` takes the upper one; only a large random run found it). Differences left: nesting over 1000 is stored as NULL (python 3.13 stores it up to several thousand levels, deeper raises `RecursionError`: exit 1, no row, traceback); an argument that is not UTF-8 is refused by the binary (python stores such a payload with `\udcXX` escapes and crashes on such a subject). Tests: tests/event-writer-rust.sh (both writers, plus tests/event-writer-sides.py), tests/event-writer-concurrent.sh.
- Outside view and hardware health (2026-10-08, not yet run on the server): `heartbeatUrl` in machine.toml (-> /etc/hs/heartbeat-url, `HS_HEARTBEAT_URL`) makes health-check.sh POST a
  priority-min "alive" to that ntfy topic at every real run; `vps/hs-watch.sh` (NOT under scripts/, no registry row: it runs on the VPS; the NixOS VPS (repo `proxyserver`, modules/watch.nix) carries a COPY as service+timer `ps-watch` with HEARTBEAT_URL_FILE /var/lib/proxyserver/heartbeat-url and ALERT_URL_FILE = its notify-url; elsewhere /etc/hs-watch.conf with HEARTBEAT_URL,
  ALERT_URL = the notifyUrl topic, SITES, MAX_AGE_MIN; state `HS_WATCH_STATE`; change both copies) polls `<topic>/json?poll=1&since=45m`, probes the public addresses (000 or 5xx = problem, 404 is fine) and alarms
  on change / daily / recovery; an unreachable ntfy.sh keeps the old verdict. Guide docs/Ausfall-von-aussen.md, tests/vps-watch.sh. health-check.sh also reports ZFS scrub errors, a ZFS scrub
  older than `scrub_days` (21) or never run, and a SnapRAID scrub older than that (`bulk-sync.sh --scrub` writes /var/lib/hs/scrub.state, `HS_SCRUB_STATE`). memtest86+ is in the boot menu
  (`boot.loader.systemd-boot.memtest86.enable`; `sudo systemctl reboot --boot-loader-menu=60`), docs/Hardware-Gesundheit.md. The legacy command names are gone (registry rows, tips and the Old names topic).

- Status document for displays (2026-10-09, `deckApi = true` in machine.toml, default off; not yet run on the server): `hs sys deck` (scripts/deck-status.sh, needs jq, tests/deck-status.sh) = ONE JSON document, schema 1, counters not rates (net rx/tx bytes, cpu jiffies: the client takes two readings), pools, disks, SMART findings, backup age, problems, instances, locked; no secrets, a source that fails is null. `hs-deck-status` (every 10 s, root) writes /run/hs-deck/deck.json (NOT /run/hs: that is mode 700 for passphrase files, so the DynamicUser API could not read it and answered 404 "no status yet"), `hs-deck-api` (scripts/deck-serve.py, DynamicUser) serves ONLY GET /status.json and /healthz on 9740 (503 when older than 60 s), firewall: private ranges + tailscale0. `gpu` (first NVIDIA card from `nvidia-smi`, MiB converted to bytes; null without one; needs nvidia-smi on the service PATH, /run/current-system/sw has it with `gpu = "nvidia"`) and `history` (the last 24 hours, one median per hour of cpu, mem, gpu, rx, tx and the share of the hour the machine answered, `boot` when the uptime went down; scripts/lib/deck-history.sh keeps samples/hours files in /var/lib/hs/deck-history, only written when HS_DECK_RECORD=1, which the hs-deck-status service sets; the proxyserver has a COPY of the lib) are new in schema 1 (clients must accept missing keys). The proxyserver repo sends the same shape (`kind: proxyserver`, modules/deck.nix, a COPY of deck-serve.py: change both). Clients (Stream Deck+ daemon, web dashboard/Tauri app, Home Assistant) live in a separate repo `homeserver-deck`, not here. ci.yml does not list tests/deck-status.sh yet (the token could not change workflows): add it by hand.

- State database (2026-10-09, docs/PLAN-state-db.md, not yet run on the server): `/var/lib/hs/state.db` (SQLite, WAL, plain system disk, serials unencrypted on purpose) is written ONLY by `scripts/state-db.py collect` (via `scripts/state.sh`; timer `hs-state-collect` every minute, `disk-event.sh` after each plug/unplug, works while the storage is locked: roles/pools of known disks are kept, a disk is `missing` only when lsblk no longer lists it, a failed source changes nothing) and by `history-record` (the status service). Tables: disks (state ok|missing|unknown; a missing disk stays until `hs disk <serial> forget`), events, smart (reallocated/pending/CRC/temp/hours over time; growth against the oldest reading of 14 days = `worse`), samples/hours (the 24 hour history, old deck-history files migrated once to `*.migrated`). Readers (`hs sys state ...`, `hs disk inventory`) open it read-only. health-check reports `disk:<serial>:missing|worse` and `state:stale`; the status document got `inventory` and takes its disks from the database while the last collect is under 120 s old; `deck-serve.py` also serves `/disks` and `/events` (files the status service writes, masked serials). `scripts/lib/deck-history.sh` is no longer used here (the proxyserver's copy is). Tests: tests/state-db.sh (python3 only). hs-ui still reads `sys monitor disks` (follow-up).

- Notifications: `notifyUrl` in machine.toml (ntfy.sh style, optional) -> /etc/hs/notify-url ->
  scripts/notify.sh (always logs with tag hs-notify, never fails its caller).
  One look for every push message (docs/PLAN-ntfy-style.md): `scripts/lib/ntfy.sh` holds the only `curl` (`ntfy_send`; notify.sh, the heartbeat in
  health-check.sh and vps/hs-watch.sh use it). A message has a CATEGORY (`hs notify --category alarm|lock|problem|ok|start|stop|info|heartbeat`;
  without it derived from the priority) that gives the icon (ntfy emoji tag) and default priority; Tags = icon + host name; the body is markdown
  (`ntfy_md`: bold lead lines stay, several lines become bullets, `Details: <command>` endings become `code`, a blank line = author laid it out,
  no bullets; backticks in a message you write by hand are kept) plus an italic footer with host and time (not on the heartbeat). The journal gets the plain text.
  The proxyserver repo carries a COPY (modules/notify/ntfy.sh, and modules/watch/hs-watch.sh): change both; tests/ntfy-style.sh compares the lib
  when ../proxyserver is next to this repo. Test fakes for `curl` must flatten newlines (the body has several lines). The timer
  hs-health-check runs scripts/health-check.sh every 15 minutes and sends only when the set
  of problems changes (state in /var/lib/hs/health.state, reminder once a day). Scheduled
  jobs have `onFailure` -> `hs-notify-failure@<unit>.service`; give new ones the same.

- Capacity alerts, mitigation, routing (2026-10-27, docs/PLAN-storage-nas.md, not yet run on the server): `scripts/lib/capacity.sh` (called by health-check.sh)
  adds `forecast:<volume>` (days until full from the `usage` readings in state.db, written via `state.sh usage-record`, read via `state.sh usage`; maths in
  scripts/forecast.py), `ssd:<dev>:wear|wear-high` (smartctl), `space:cache-backlog`. Setting `autoMitigate` (default false) = level 1: a failing disk or a
  degraded pool/bulk member makes the health check write /run/hs-bulk.paused; `bulk_lock_job` and cache-mover.sh skip while it exists (a pool change never);
  `hs health resume` lifts it and acknowledges its causes. `hs health ack|unack <id>` (/var/lib/hs/health-ack) silences a problem until it clears.
  notify.sh: setting `quietHours` holds priorities below high until the window ends (one digest, /var/lib/hs/notify-held), `notifyUrlSecond` +
  `notifySecondMinPriority` = second ntfy-style channel. lib/ntfy.sh is unchanged (nothing to mirror in the proxyserver repo). Schema keys must not contain
  digits (tests/schema.sh matches defaults.nix names with letters only). Tests: tests/capacity.sh, mitigation.sh, notify-route.sh.

- History (optional): `metrics = true` in machine.toml switches on node-exporter (9100, plus
  /var/lib/hs/metrics/hs.prom written by health-check.sh) and smartctl-exporter (9633), open
  to private addresses only. `hs recipe monitoring` sets that line, rebuilds, enables Incus
  metrics (8444, no auth) and installs Prometheus + Grafana in the container `monitoring`
  (Grafana, anonymous viewing, random admin password in /var/lib/hs/grafana-admin; home
  dashboard generated from scripts/recipes/files/homeserver-dashboard.json). health-check.sh
  stays the only alarm. `hs recipe uptime-kuma` = service checks. Logs (opt-in preference LOGS, asked at first setup, an
  existing monitoring container keeps no until `hs recipe monitoring --ask`; RECIPE_LOGS=yes|no):
  Loki and Grafana Alloy (apt.grafana.com) in the monitoring container, Alloy reads the host journal
  through the read-only disk device `hs-journal` (/var/log/journal -> /var/log/host-journal). The
  recipe (as root) gives the container's gid 62 (host id from volatile.idmap.current, 1000062) a read
  ACL on /var/log/journal (`setfacl`, also as default for new files): mapping systemd-journal with
  raw.idmap is impossible without a subgid rebuild (/etc/subgid has only root:100 and root:1000).
  Container side: group `hs-journal` (gid 62), drop-in alloy.service.d/hs-journal.conf. Labels job,
  host, unit (kernel, session), transport, level (emerg|alert|crit|error|...). Grafana datasource
  uid loki, dashboard "Errors" (uid hs-errors), retention = the Prometheus days. Grafana shows
  dashboards without a login, so the error lines (and Explore with source Loki, if the Viewer role
  may use it) are visible to everyone who reaches Grafana: never give it a Zoraxy rule. Test: throwaway
  container, RECIPE_SKIP_HOST=1, HS_JOURNAL_DIR=<copy of the journal in a dir named like the machine id>. Recipes share
  scripts/recipes/_lib.sh (files starting with "_" are not recipes): `spin`/`in_ct` show one
  line per step with gum (plain lines without gum, a pipe, or HS_PLAIN=1) and print a step's
  output only when it fails; `fixed_address` reserves in UniFi and restarts the container
  itself until it has the address (the router often hands out the old one at first); test them without root
  with RECIPE_NAME=<test-name> HS_STATE_DIR=/tmp/... (monitoring: RECIPE_SKIP_HOST=1).

- Prometheus runs on the HOST (2026-10-09, not yet run on the server; supersedes "Prometheus ... in the container" above): with `metrics = true` configuration.nix runs `services.prometheus` on 127.0.0.1:9090 (jobs server, disks, incus; instance label = hostName; data on the system disk; `metricsDays` 30 and `metricsMaxGB` 5 in machine.toml, both limits apply), no dependency on incus/zfs/bulk/samba and no lock-marker condition, so host numbers have no gap while the storage is locked (the incus job is just down). Grafana in `monitoring` reaches it through the Incus proxy device `prometheus` (`bind=instance`, listen and connect 127.0.0.1:9090; no firewall change). `hs recipe monitoring` no longer installs Prometheus; an older container's own Prometheus is stopped and disabled BEFORE the device is added (same port; its data is left). The recipe's days answer is written to `metricsDays` (+ rebuild) and also sets Loki's retention. The status document values are not exported to Prometheus (skipped on purpose). tests/monitoring-host.sh (static + dry run; not in ci.yml yet: add by hand).

## Graphics

- Graphics: NVIDIA RTX 4060 (driver on the host) and the Intel chip of the CPU (i915).
  NVIDIA into a container: `nvidia.runtime=true` + `nvidia.driver.capabilities=all` + a
  `gpu` device with `pci=<address>`, then restart. Incus' hook mounts the host's driver
  libraries at every start, but on NixOS it can't run ldconfig, so the container needs
  `ldconfig` at boot (unit hs-nvidia-libs.service); nvidia-smi is not mounted, test with an
  encode instead. `nvidia_gpu` in scripts/recipes/_lib.sh does all of it. The CDI id
  (`id=nvidia.com/gpu=0`) does NOT work here: Incus builds the CDI devices itself through
  NVIDIA's library and most likely can't load libnvidia-ml, which NixOS keeps in
  /run/opengl-driver/lib ("Failed to detect requested GPU device"). Intel chip: `gpu
  pci=<address> gid=<render gid in the container>` (hot-add). `hs recipe jellyfin` takes the
  NVIDIA card, else the Intel/AMD chip. Passing args after `su -c` that start with "-" get
  eaten by su: build one command string.


## Round of 2026-10-11 (none of it run on the server yet)

- UPS (optional, `ups` in machine.toml: a driver string or `{ driver, name, port, shutdownMinutes, lowBatteryPercent }`, default off; docs/USV.md): configuration.nix turns on NUT `power.ups` in standalone mode (option names written from memory: run `nixos-rebuild dry-build` with `ups` set first) and writes `/etc/hs/ups` (name, shutdownMinutes). `scripts/ups.sh`: `hs ups` shows charge, runtime and load; `hs sys ups status` prints key<TAB>value lines from `upsc` (state online|battery|low|unknown, reachable, replace), exit 0 even when unreachable; `event` is upsmon's NOTIFYCMD: ONBATT sends an alarm and starts the transient unit `hs-ups-deadline` (systemd-run, after shutdownMinutes), ONLINE sends ok and stops it, SHUTDOWN/FSD sends stop, COMMBAD and REPLBATT send problem; `deadline` runs `upsmon -c fsd` if still on battery. Health problems `ups:unreachable|onbattery|lowbattery|replace`. Knobs HS_UPS_CONF, HS_UPSC, HS_NOTIFY, HS_SYSTEMD_RUN, HS_SYSTEMCTL, HS_UPSMON, HS_POWEROFF; tests/ups.sh. Open: whether `upsmon -c fsd` cuts the UPS output after the shutdown; the BIOS needs "Power On after AC loss".
- Drift, rollback, expiry: `rebuild.sh` writes `/var/lib/hs/last-rebuild-rev` (rev, dirty, time) after each successful switch; `health-check.sh` reports `config:dirty|diverged|ahead|unbuilt` from local git only (no fetch, no build; behind upstream is not a problem). `hs update` safety net (when `HS_UPDATE_NOTIFY` is set, i.e. started by `hs update`): a switch that fails after starting, or sshd/Incus not answering afterwards, runs `nixos-rebuild switch --rollback` and pushes a message; a terminal is asked first, `--yes` or no terminal rolls back at once, `--no-rollback` disables it; newly failed units only warn; the check is a small subset of `hs smoke`. After it, `rebuild.sh` watches `health-check.sh --keys` (keys only, sends and writes nothing) for up to 5 minutes (HS_HEALTH_WINDOW, HS_HEALTH_INTERVAL, HS_HEALTH_CHECK): a key that was not there before the switch (`config:*` ignored) and is still there at the end rolls back the same way; it ends early when nothing new is left, and is skipped while storage is locked and with `--no-rollback`. Knobs HS_CURRENT_SYSTEM, HS_POST_WAIT, HS_POST_TRIES, HS_UPDATE_YES, HS_NO_ROLLBACK; tests/update-rollback.sh. Expiry: `/var/lib/hs/expiry` (name TAB ISO date TAB how to renew) via `hs expiry add|list|remove` (scripts/expiry.sh, `--list` machine-readable); health `expiry:<name>:soon` (30 days or fewer), `:due` (7 or fewer), `:expired`, `:invalid`; knob HS_EXPIRY_TODAY; docs/Ablaufdaten.md.
- Container restore drill: `hs backup drill ct [<name>]` (`cmd_drill_ct` in backup.sh, scripts/lib/ct-image.py) restores the container drilled longest ago (never-drilled first, smallest first; log `/var/lib/hs/backup-drill-ct`) from its newest `ct:<name>` snapshot into `HS_DRILL_TMP` (default /var/tmp), packs an Incus image with the ids unshifted (base = uid of the rootfs folder), `image import`, `init --no-profiles` with only a root disk (no NIC, so no MAC or address clash), starts it and checks `incus exec true` (systemd state is only reported); `hs-drill-*` is always deleted (EXIT/INT/TERM trap plus a sweep at the start). It also unpacks the `backup-dc` tar from the host snapshot and looks for `sam.ldb`; restoring into a new DC stays manual (docs/Neuaufbau.md). State keys `drill_ct_ok`, `drill_ct_name`, `drill_dc_ok`; health `backup:drill-ct` after 90 days once one succeeded; timer `hs-backup-drill-ct` on the 22nd at 05:30. Knobs HS_INCUS, HS_DRILL_TMP, HS_DRILL_WAIT, HS_DRILL_POOL. Unverified: image import of the unshifted tarball, `incus init --no-profiles` on Incus 7 (fallback `-s default`), restic JSON field names.
- Smoke coverage and cheat sheet: `hs smoke --coverage` (runs nothing): every user row flagged `reads` in registry.tsv needs a probe in `default_probes()` (scripts/smoke.sh: label, words, ok exit codes, optional time limit); there is no list of rows left out (#1450), and tests/smoke.sh fails otherwise, so adding a read-only command means adding its probe. `hs cheatsheet [--out f]` (scripts/cheatsheet.sh, tests/cheatsheet.sh) prints a one-page German Markdown sheet from the rows with a `cheat:<group>` flag (server disks shares users backup update trouble; 20 to 25 rows). The docs site is English only and has no page for it.
- Tests: `tests/run-all.sh` discovers every `tests/*.sh` (`--list`, `--only <glob>`, `--jobs N`, `--shard I/N` for the four CI runners, `--root-only`); root tests (a `need_root` line) run only with `HS_TEST_ROOT=1`, `zfs-vm` only with `HS_TEST_VM=1`, exit 77 = skipped; ci.yml calls it, so a new test needs no list entry. tests/i18n.sh already failed on main (stale catalog): clean up in a separate task.
- Torrents (`hs recipe qbittorrent`, docs/Torrents mit VPN.md): container `qbittorrent` (Docker, .20-.29), ONE compose of gluetun + qBittorrent with `network_mode: service:gluetun` (no network outside the VPN by construction). The VPN account (setting `VPN_PROVIDER`, `VPN_TYPE` wireguard|openvpn; key/user typed with `ask_secret`) lives only in `/opt/qbittorrent/gluetun.env` inside the container (0600; delete it to re-ask); needs the Incus device `tun` (unix-char /dev/net/tun). Share `media` at `/media`, torrents in `/media/downloads/torrents` (hard-link import by Radarr/Sonarr); web UI port from `port_setting`; `LAN` setting for `FIREWALL_OUTBOUND_SUBNETS`; never a Zoraxy rule. Unverified: gluetun with a tun device in an unprivileged container, the seeded qBittorrent.conf keys, `FIREWALL_OUTBOUND_SUBNETS` reaching the published port. Every recipe's closing `box` is short and ends with `$(docs_hint <slug>)`; the older recipes' details are in docs/Rezepte im Detail.md; tests/media-recipes.sh fails for a recipe without a hint or with a hint whose guide file does not exist.
- Checklist for the real server: docs/Pruefliste-Server.md (phases 0-6, results table).

## Web live state, browser side (2026-10-29)

`web/src/live.svelte.js` (`live = { open, gen }`, `startLive`/`stopLive`, called from App.svelte while a user is signed in and `features.live`) wraps one EventSource on `/api/events`: `changed` sets `live.gen[topic]`, `open`/`up` set `live.open`, `error`/`down` clear it. `poll(path, ms, topic)` in data.svelte.js reads `live.gen[topic]` so a change re-runs the effect; with the stream open it sets no timer. The timing rule is the plain function `nextDelay` in web/src/polldelay.js (tests/web-live.mjs, run by tests/web-live.sh): a failed read waits the interval, a 503 with `retry_after` waits that long. Only Summary passes a topic (`status`); Shell, Health, Vault and Encryption still poll their own `status`. Not run in a browser or against a real Redis (Redis was removed in 0.10, ADR 0026; the stream is now fed by the state database); the frontend build was not run (no node_modules here). Ratchet (#482): every READS entry without a `topic` and every timed `poll()` has a row in scripts/lib/read-reasons.tsv, and the number of timed call sites in scripts/lib/timed-reads.max only goes down (`python3 scripts/dev/reads-inventory.py --check`, tests/reads-ratchet.sh).

## Terminal commands and the live state (2026-11-21)

A terminal command tells the open pages what it changed through the dispatcher: a registry row with the flag `changes` makes `scripts/lib/hs.sh` call `live_refresh @<group>` after the script, for EVERY `topic:` word of the row (a package install is `topic:system,topic:instances`: it changes the apps and the containers). The hook runs after a failure too; a `long` job asks for `--all` when it ends (job.sh). So a new command is covered by flagging its row `changes` with the right topic; a mutating verb flagged `reads` is the usual miss (`hs snapshots` was one row for `run`, `<share> on|off` and the list). tests/commands.sh checks the registry: no row ending in a changing word is flagged `reads`, every group a `changes` row names is woken by a live topic, and one row per area is checked by name; tests/live-hook.sh checks the multi-topic call. Audit of 2026-11-21: all other user rows with `changes` already had a topic; no row had neither flag. Not tested on hardware yet: a share added in the terminal showing on the open Shares page, and `hs ct <name> remove` taking the app off the Apps page.

## Plan dialog: skeleton, cancel, plan cache (2026-10-29)

PLAN-web-cache.md phase 1. CreateDialog asks for the plan at once on open (no 300 ms wait), later 300 ms after the last edit; each question has an AbortController and the effect cleanup aborts it. `planKey` (the form state the shown plan answers) must equal `wantKey` (the form now) for Start; the key is kept in memory only. While a plan is asked the old one is dimmed. PlanDialog aborts on close.

Backend (scripts/web-serve.py): `_run_watched` runs a plan in its own session, polls every 0.2 s and kills the process group (TERM, 2 s, KILL) when the browser closed the connection (`_client_gone`: readable and a peek reads nothing) or after 60 s. Only plans: a plan changes nothing. A start keeps plain `_run`, so a closed tab never kills a running change, and a start is never cached. `Plans` keeps finished plans `HS_WEB_PLAN_TTL` s (default 60 since 2026-11-01, was 5; env only, 0 = off), key (area, args), at most 64. Never cached: a plan with stdin, an entry that takes stdin or a selection, a plan without its own `status` line, a failed run, `secret` in the answer. Every start clears the cache through `reads.clear()` (`on_clear`), whatever its outcome, because a failed start may still have changed something; a plan that started before a clear is not stored (`gen`). `_run is _run_plain` is false only in tests that replace `_run`: they keep their fake and run without the cache, so older tests needed no change; new tests replace `_run_watched`.

Every plan and start prints one line `web timing: <verb> <shape> <ms> ms <how> rc=<rc> status=<status>` (how: run, cached, timeout, gone). The shape comes from `change_shape`: fixed words and option flags stay, every value is `*`, stdin never. Read it with `journalctl -u hs-web | grep 'web timing'`. Unverified: that browsers close the connection on abort, that no plan starts a process outside its group, and that the start scripts check again when a cached plan is up to 5 s old. The old `web change:` line still logs values. Not tested on hardware yet; the frontend build was not run here.

## Public gateway, direct mode with Let's Encrypt (2026-10-30)

Phase 3 of .work/services-paths, beside the tunnel variant (phase 2, `traefik-public`). Options (config/schema.toml): `gatewayAcmeEmail` (empty = off), `gatewayAcmeStaging` (default true), `gatewayDirectDomains` (runtime setting, applied by `hs services apply`). Resolver `hs-le` uses TLS-ALPN-01 only; staging and production have separate storage in `/var/lib/hs-gateway/acme`, which the backup includes. `hs-deadend` is dropped only while ACME is on; direct hosts get `d-` routers; passthrough domains keep their own certificates. `hs sys gateway certs` (host, state, until) and the status rows `acme` and `public_proxy` are new. User docs: capabilities/gateway/guide.md. Not tested on hardware yet: no certificate was ever requested, and the 443 reachability failure mode is described from the ACME rules, not seen.

## Rust behind hs sys (2026-11, ADR 0001)

The first group is in Rust: `hs sys secrets plan|start` (#127, hobnix-core `secrets`, hobnix-cli `secrets`). The dispatcher form is a row whose script is `rust:<subcommand>`: `hs` runs `$HOBNIX_BIN` or `hobnix` from PATH with the same arguments (exit 2 if HOBNIX_BIN is not a program), and the flag `fallback:<script>` names the script that runs while there is no binary; core `sys` rows only, not `long`. Tests: tests/vault-change-rust.sh (tests/vault-change.sh unchanged against the binary, then shell and Rust side by side) and the CI rust job. No `hs sys` line changed, and the two registry rows still name vault-change.sh (the switch waits for the Nix build, #125). Not run on the server yet; the server has no hobnix binary until the Nix build, so the rows would use the fallback there.

## Job record writer (#131)

`scripts/job-record.py` (stdlib) writes the job record of ADR 0004 to `HS_JOBS_DIR` (default `/var/lib/hs/jobs`): `new`, `run`, `step`, `progress`, `finish`, `get`; atomic (updates: temp file, `os.replace`; since #1462 a new record gets its name by `os.link` from the written temp file `<id>.json.<pid>.new.tmp`, which never replaces a record, and takes another id when the name exists, 10 tries), retention after `new`, step/progress rate-limited to one write a second per job (a `<id>.<kind>.stamp` file holds the time). `hs_job` (scripts/lib/job.sh) creates the record before `systemd-run`, hands the id to the unit as `HS_JOB_ID`, and the wrapper runs `run` and `finish` around the command; all best effort, a job runs without a record. `source` is `web` for HS_CALLER `web` or `ui`, `extension` for `ext`, `timer` for `timer`, else `cli`. Helpers `hs_job_step` and `hs_job_progress` are no-ops without `HS_JOB_ID`. Not done here: the `sys jobs record(s)` rows. Test: tests/job-record.sh. Not run on the server yet.

Reconcile (#133, ADR 0004 decision 6): `job-record.py reconcile` looks at every record that is `queued` or `running` and asks `systemctl is-active <unit>` (knob `HS_SYSTEMCTL`); anything but active/activating makes it `interrupted` (`ended` = the boot time from `/proc/uptime`, knob `HS_UPTIME_FILE`, when it started before it, else now; `exit` null; `error.category` `interrupted`), under the record's lock, stale stamps removed, idempotent, one line `id<TAB>slug<TAB>description` per record on stdout, exit 1 if a file is not valid JSON (the others are still done). `scripts/job-reconcile.sh` (service `hs-job-reconcile`, oneshot at boot, before `hs-web`, no `onFailure`, always exits 0) sends ONE push (category problem, priority high, English like the other pushes) with the count and up to five descriptions. It only marks and tells: it never re-runs or resumes a job. Test: tests/job-reconcile.sh (knob `HS_JOB_NOTIFY` stands in for notify.sh). The Nix unit is not evaluated or run on the server yet.

Cancel (#135, ADR 0004 decisions 3-5): `job-record.py find-unit UNIT` prints the newest queued/running record of a unit (the `.service` suffix is optional, `hs_job` stores the unit without it); `cancel ID --by NAME --safe yes|no` sets `cancelled`, `ended`, `cancel` {requested_by, at, safe} under the lock, exit 1 "job already finished" otherwise; `finish` keeps a cancelled record cancelled (stores `exit`, keeps `ended` and `cancel`); `cancelled ID` exits 0 for a cancelled record. `hs_job_cancelled` (scripts/lib/job.sh) lets a long job poll and stop cleanly at a safe point. `jobs-change.sh stop` looks the record up (a unit without one, such as a timer service, stops as before), cancels it BEFORE `systemctl stop` (best effort; `safe` is `no` for the red units), and the plan gains the note "The job record will say cancelled by <name>". Tests: tests/job-record.sh, tests/jobs-change.sh. Not run on the server yet.

Update channels (issue #231, docs/PLAN-channels.md, core only): the setting `updateChannel` (`stable` default, `beta`, `edge`; `store = "settings"`, page updates) is read by scripts/lib/update-channel.sh (`uc_channel`, `uc_target`, `uc_verify`, `uc_rank`, `uc_last`/`uc_remember` with the state file `update-channel`). `uc_target` prints `kind<TAB>ref<TAB>label`: edge = `branch origin/develop`; stable = newest `vX.Y.Z` tag; beta = newest `vX.Y.Z` or `vX.Y.Z-beta.N` by semver order (own awk key and `sort`, not `versionsort.suffix`); no tag = kind `none`, and `hs update` then merges `@{u}` as the old `pull --ff-only` did. `hs update` now fetches with `--tags --prune --force`, verifies the tag against config/trusted-keys/server.allowed_signers (missing or empty file: refuses with a hint), refuses a tag older than HEAD, checks it out detached; edge checks out (or creates) the local `develop` and fast-forwards. Beta/edge without a terminal and without `--yes` stop with a warning and exit 3 (so a timer does not look successful); going up a channel asks for the name (not with `--yes`, which the web jobs pass: system-change.sh adds it when HS_CALLER is web or ui). A tag whose own `tag` line differs from its ref is refused, and local commits no remote has make the update refuse. `hs update --preview` compares with the same target. One new line `channel: <name> (<label>)` in both. Not done: `hs pkg`, installer ISO, `release.sh beta`, the real release key, web Settings text. tests/update-channel.sh; not run on a real server.

Rust (#137, ADR 0001 "Job store"): the writer also exists as `hobnix job-record` (rust/hobnix-core `jobs`, rust/hobnix-cli `jobs`); `hs_job_record` in scripts/lib/job.sh picks it (`HOBNIX_BIN`, else `hobnix` on PATH) unless `HS_JOB_RECORD=python`, else job-record.py runs as before. The record files, stdout and exit codes are the same byte for byte (tests/job-record-rust.sh); only the stderr prefix is `hobnix:` instead of `job-record:`. Mirrored on purpose: the lock file is made from the id as given before the id is checked, `save` writes to the id inside the record, a `.lock` stays behind when reconcile skips a record. Different on purpose: a record field of the wrong JSON type is "not valid JSON" (Python carries it along), `-h` is a bad argument.

Instance start/stop as Rust core jobs (#1342): steps 2-3 in #1558. Step 4 (#1564): ct-change.sh hands start and stop to the core when `hobnix` is installed, else the bash path runs as before; the record key is `ct <ct> start|stop`, and a record the core writes bumps `reads:jobs-records`. Step 5 (#1563): the web refreshes only the one resource, `instance:<name>`. The bash fallback is removed after the beta (owner decision). Core jobs get `job.*` events in #1565. Not tested on hardware yet.

Core job events (#1565): a core job (rust/hobnix-core `runner`) writes the same `job.*` rows as `hs_job_record`: the text and payload come from `JobEvent` (runner/events.rs), written by `LogEvents` through `Scripts::emit_event` = scripts/lib/event-emit.sh, the writer bash uses, so the level comes from event-kinds.tsv. Order: claim -> job.queued; begin -> job.running; end write -> locks back -> the end event (ok, failed with `exit` 1 also for a refused job, skipped, cancelled) -> refresh signal. No event before its record write, no end event when the end write failed, a failed emit only adds a problem. A unit systemd refuses and a cut-off start send job.failed `job could not be started` without `exit`. `hobnix job stop` writes the one job.cancelled `job stopped by <who>` of a core stop (jobs-change.sh no longer does on that path); `StoreBook::stopped` counts records up only when it ended one. The end event follows the state `JobBook::end` read back from the record: a job that fails after a stop request ends `cancelled` and sends job.cancelled `job stopped`, as lib/job.sh's `finish`. Reconcile of a core record goes through `hs_job_record reconcile`, which sends job.interrupted, or job.failed `job could not be started` (no exit) for a cut-off core start it ended failed. tests/fixtures/job-events.tsv is the shared shape: runner/events.rs and tests/job-events-shape.sh both compare against it. Not run on the server yet.

## Automatic app updates, hidden (#470, step 13 of PLAN-app-lifecycle, 2026-11-16)

EXPERIMENTAL, off, not shown anywhere. Not tested on hardware yet. Decision D12: the policy value `automatic` exists but cannot be set unless the
hidden setting `appsAutoupdateEnabled` (schema, store settings, not settable from the web, default false) is `true`; `hs sys apps policy <inst> automatic`
is refused otherwise (scripts/app_version.py `cmd_policy`). The CLI help, the Apps page and the wizard never offer it, and a stored `automatic`
reads as `notify` in `sys apps versions` (the list keeps its shape).

- **Timer** `hs-apps-autoupdate` (configuration.nix, every half hour) runs `scripts/apps-autoupdate.sh` (registry row `apps autoupdate`, flag nohelp) over
  `scripts/app_autoupdate.py`. It does nothing while the switch is off or the local time is outside `appsAutoupdateWindow` (default `03:00-05:00`, may
  pass midnight). It always exits 0, so the unit never fails because an app did.
- **Per app with policy automatic**: only a package whose recorded repository (installed.toml) AND whose new release come from a default repository
  (config/package-repos.toml); only a patch or minor change (a different major of the app version or of the package version is never applied: one
  notification "major update waiting"); a diff that touches `needs`/`requires`/`permissions`, `commands.tsv` or `[web.*]`, or asks for new permissions,
  is not applied either (one notification). Otherwise: snapshot of the instance (`manage-ct.sh <ct> --snapshot autoupdate-<date>-<time>`), `pkg update --yes`,
  `hs recipe <name>`, then the declared health check (`sys apps health`, waits `HS_AUTOUPDATE_WAIT` s, default 60; an app without a declaration passes).
- **Rollback order** on any failure after the snapshot: restore the snapshot first (the data), then `pkg rollback` (the package copy), so both agree;
  the policy goes back to `notify`; ONE push message ("did not work ... put back" or "putting it back FAILED"). `/var/lib/hs/apps-autoupdate.json` keeps
  the last message per instance (`failed:<version>`, `major:<version>`, `manual:<version>`), so the same case is announced once.
- **An app with several instances** (only pelican, 2026-11-30): its rows are grouped by recipe name (a `--name` second copy is never listed, so a group
  is never two installs). It runs only when EVERY existing instance is on automatic (owner decision; else none is touched; the weekly summary of offered
  updates is unchanged). Every instance is snapshotted before the first change (one snapshot fails: nothing is updated), the recipe runs once without
  `--name` (also when only one of the two exists), every health check must pass, and a failure restores all of them. Messages are keyed to the first
  instance. A recipe with one instance named unlike it (matrix-hook, domain) still gets `--name`: domain needs it on a second
  server (without it, and without `--join`, its recipe means `dc1`), at the price that recipe.sh then records no applied version.
- **Instance locks** (#1339, ADR 0038, 2026-11-30, not tested on hardware): the read-only checks hold nothing. Where the first change would come,
  app_autoupdate.py starts `lib/ilock.sh hold <the app's existing instances> -- bash apps-autoupdate.sh --apply <app> <instances>` (by that file name,
  because it is the holder's name in other commands' refusals). The second half asks everything again (switch, same instances, every policy
  automatic, market, versions, diff) and does snapshot to way back. Only manage-ct.sh and recipe.sh get the descriptors (`sh(..., locked=True)`:
  `pass_fds` and HS_ILOCK_HELD, which main() takes out of the environment): a child that outlives its call, as an ssh master of a package git
  call could, would keep the lock. Waiting is the library's (timer 1800 s per app, quiet exit during a pool change, a person refused at once).
  `instance.busy`: nothing changed, policy kept, for the timer one push per app and version (key `busy:<version>`). A refusal and the child's own
  failure both end with status 1; they differ by the lines (`result`, or `code`). Known limits: the domain recipe's own `rebuild.sh` (only while
  the server has not joined) is refused with `instance.lock-order` under these locks, so such an update fails and is restored; the monitoring
  recipe's direct `nixos-rebuild switch` takes no lock.
- **A step that does not end, and a cut-off run** (review, 2026-11-30): a locked step runs with `start_new_session` and the whole session is
  ended (TERM, 30 s, KILL, 30 s) after every end of the step, also a normal one. The old `subprocess.run` killed only the direct child, and a
  step's processes went on during the restore, holding the locks. The session, not the process group: `timeout` in a recipe makes its own group. Ctrl-C does not reach
  another session, so SIGINT, SIGTERM and SIGHUP are caught and end the step. A stop of the unit still reaches it: KillMode stays the default
  (control-group; tests/instance-lock-switch.sh holds that none is set). What cannot be ended is named and nothing is restored over it. A process
  that makes a session of its own is not seen. The second half prints `started`, `taking` and `snapshot` lines; ending without `result` after a
  `snapshot` line is a cut-off update: no automatic restore (owner), one message with the snapshots, policy notify. The label has the time, so a
  snapshot that was left behind cannot make the next run's snapshot fail. Not covered: both halves killed at once (SIGKILL of the unit, power
  cut) leaves no message and the policy stays automatic. The lock check of that message runs without HS_CALLER (a timer's take ends with 0
  during a pool change). A stop gets systemd's 90 s, so it has its own limits (STOP_*: step 20 + 5, first half 35 + 5, lock check 5, push 25;
  70 s at most, and a push that takes longer is given up). The step's output is not read, and the second half prints into files.
  `ilock_detach` keeps no process out of this: a daemon a step starts directly (not through systemd) ends with the step; today only rebuild.sh
  uses it, and it is refused under these locks.
- **A switch leaves the running update alone** (owner, 2026-11-30): `restartIfChanged = false` on the unit. Read in switch-to-configuration-ng of
  the pinned nixpkgs (config/nixpkgs-pin.toml, rev 5b31ff94): for a changed unit that is active or activating, `X-RestartIfChanged=false` puts it
  into the units to skip before `stopIfChanged` is looked at, so it is neither stopped nor started. With the default it would be stopped (an update
  cut off halfway) and started again, and the switch awaits that start job: for a oneshot it ends with the script, which would wait for the lock
  `hs update` holds, 30 minutes per app. A unit that the new system no longer has is stopped anyway (here only when a server becomes an edge
  node). Held by tests/instance-lock-switch.sh.
- **Window** (owner, 2026-11-30): a timer asks the quiet window again just before an app's first change, without the locks when its turn comes and
  with them after the wait. Closed: the app is skipped, nothing else changes. A person's run asks at the start only.
- **Worst case**: a recipe of a signed, default-repository package runs as root unattended and breaks an app; the snapshot restore itself fails.
  Protection: patch/minor only, default repositories only, trust-rule diff check, snapshot first, health check, rollback, one message, off by default.
  Snapshots are not pruned yet (one per update). Shared storage and volumes are not part of an Incus snapshot.
- Tests: tests/apps-autoupdate.sh (fakes for incus, pkg, manage-ct, recipe, health, push). Hardware test still to do (step 18): a pinned-image app updates
  through the plan; an update that breaks the health check is rolled back.

## App lifecycle docs and CI lessons (step 17, 2026-11-16)

Two lessons from finishing PLAN-app-lifecycle. Not tested on hardware yet.

- **Fakes in tests must be `chmod +x`.** A fake command written by a test (incus, unifi, pkg, recipe) that is not executable fails on Linux CI with
  "permission denied" while it passes on Windows, where the executable bit does not exist. Every fake gets `chmod +x` when the test writes it.
- **A recipes-repo check needs core `develop` at the same API level.** The `check` of hobnix/recipes validates against core `develop`; the recipes of step 14
  use API level 9, which only branch `0.6` has. So the recipes pull requests hobnix/recipes#33 and #34 wait until 0.6 reaches `develop`; merging them
  earlier turns the recipes CI red for a reason that is not in the recipes.

## Inventory of instance changes for the per-instance lock (#1339, #1342, 2026-11-29)

Made on develop 171f394f before any lock exists. Nothing was run on a server. `scripts/dev/instance_lock_scan.py` finds the changes
(it reports and never fails; self-test tests/instance-lock-scan-self.sh; its docstring and the tables at its top are the definition of a change
and the list of what it cannot see). The line numbers are a snapshot: run the scanner for the current list.

**What the scanner finds** in the code that runs on a server (develop 37fed67d): 90 changes on 88 lines, none through `ilock` (it does not
exist yet), none in Python or Nix, no `exec-stop`, and 7 forms it refuses (`unreadable`, "cannot be read, rewrite it"; below; rewritten
since, see "Step W2"). Apart from
the findings it lists 11 entries that an instance is handed and it does not read (`outside-rule`, below). "Runs on a server" is derived:
scripts/ without scripts/dev, capabilities/*.nix, configuration.nix, and each file of scripts/dev that this code names as a path (today
build-iso.sh, nested.sh, testlab-browser.py, and what nested.sh names or imports: nested_check.py, nested_lib.py, nested_stages.py). A file
of scripts/dev named in pieces ("$here/dev/$x") cannot be added to that set, so it is refused (today there is none).

| File (scripts/) | Changes: lines |
|---|---|
| manage-ct.sh | 32: 101, 240-249, 283-312, 353-382, 407-442 (430 has two), 459 |
| recipes/_lib.sh | 14: 140, 147, 226, 247, 263, 264, 280, 285-289, 609 (two, inside `bash -c`), 645 |
| testlab.sh | 11: 191, 192, 369, 374-378, 384, 432, 461, 462 |
| backup.sh | 6: 1120, 1183 (drill delete), 1218, 1221 (drill init, start), 1551, 1558 (restore) |
| create-share.sh | 6: 144-172 |
| docker.sh | 4: 442, 737, 819, 834 |
| mac.sh, manage-shares.sh, remote.sh, storage-incident.sh | 2 each: 29, 30; 312, 314; 552, 560; 436, 446 |
| share-cache.sh, share-delete.sh, lib/created-remove.sh | 1 each: 85; 75; 47 |
| dev/nested.sh (run by `hs testlab` from the checkout of the tested ref, on its own VMs) | 6: 84, 100, 103, 104, 109, 114 |

**With the definitions of 2026-11-29** (checked program, `systemctl`, own disk volumes; on a912c591 plus that change): 118 findings, 117
not locked (the locked one is `ict "$@"` in ilock.sh, the "run as a program" form; before: 113). Gone: ilock.sh `dynamic` for `ict` itself.
New: unlock.sh:56 (`systemctl start incus-startup.service`) and four `dynamic` volume changes whose type is not written out
(lib/created-remove.sh:48, manage-ct.sh:352, testlab.sh:193 and :430). Read by hand, these are volumes of shares, of the test lab or from
the record of what an install created; no changing `storage volume` command on develop writes out an instance's disk. Through `ict`, which
sees the expanded word, they count as locked. The loop of unlock.sh (:53) that starts incus.service and incus.socket is no finding (below).

**The rule** (owner, https://github.com/hobnix/core/issues/1339#issuecomment-7254338912 item 2): the lock covers the changes made from
outside an instance. A command run inside an instance is no change, except a reboot or shutdown written out in Hobnix's own code.

**Definition, where it needs words:** `file`, `export` and reads are no change. `config set|unset` with a written-out key that holds a
dot is a setting of the server (an instance name has no dot). `profile set|unset|edit|device add|remove|set|unset|override` and `profile
assign|apply|add|remove` are changes (a profile is part of every instance that uses it). `image ...` changes no instance. **Own disk
volume** (owner, 2026-11-29): `storage volume create|add|delete|rm|remove|rename|set|unset|edit|rebuild|restore` and `storage volume
snapshot create|add|delete|rm|remove|rename|restore` change the instance when the volume is `container/<name>` or
`virtual-machine/<name>[/<snapshot>]`; every other volume word is a custom volume (a share's) and no instance. `attach|detach` need the
instance they name and, for such a volume, its owner; `attach-profile|detach-profile` need all. `storage volume file ...` is like `file`.
`copy|move` copy custom volumes only (`<pool>/<volume>/<snapshot>`), so `p/container/a` is ambiguous: `ict` refuses it and the scanner
reports it. A volume word whose type is not written out is `dynamic` in the scanner; `ict` reads the expanded word and refuses what it
cannot read (an unknown verb or option, a missing volume, an empty instance name). The forms were read from the Incus CLI source (branches
stable-6.0 and main, cmd/incus/storage_volume.go: `parseVolume`), not tried against an installed Incus; `nbd` and `bitmap` (main only) are
refused by `ict` and not seen by the scanner. No flag picks a volume's type (same branches, also storage.go and main.go for flags of the
parents, on main storage_volume_snapshot.go and storage_volume_file.go): `--type` is only the content of `volume create` (main also `-t`),
the kind of `volume import` and of `volume file create`. **Parts of the check:** a definition, alias or `unset -f` of an `ilock*` function
outside ilock.sh and incus-targets.sh, of `refuse_code` outside refuse-code.sh or of `lock_fd_mode` outside bulklock.sh is refused (none on
develop; tests/ is not among the paths read). **`systemctl`** (also variants by `--now` and `kill`; not a plain `reload`) on incus.service,
incus.socket or incus-startup.service is a change. **Checked program:** a function whose whole body is `ilock_require "$@"` (ended by `;`
or a new line) and then `[NAME=value ...] <program> "$@"` is no finding, nor are its calls, except for a stop in what an instance reads
from its input. Any other shape is judged as before. `query` with arguments that may stand for any number of words is `dynamic` (they may hold `-X`). On the socket, PUT/PATCH/DELETE
on an instance and a POST that makes, moves, snapshots or rebuilds one are changes; the POST of a console or exec is not. Inside an `exec`,
written-out reboot, poweroff, halt, shutdown or `systemctl` with one of these (or kexec) is `exec-stop`. The scanner is stricter than
"`ilock` earlier on the same line": the lock must be on the same command (or on the `bash -c` around it); it does not carry over `&&`, into a
`$(...)` that runs first, or from an earlier `ilock_hold`.

**Followed or refused** (owner, 2026-11-29: the scanner refuses unusual forms instead of following them). Followed:
`$(...)` and backticks; `bash|sh|su -c` text; inside an instance the command, `-c` text, a here document and a here string; a variable that
holds the program; a function whose whole body is `program [words] "$@"`, and a checked program (above). The counts are the places on develop
(core, and the recipes below) that a refusal hits in that snapshot; "Step W2" below says what became of them.

| Form | Refused when | Places |
|---|---|---|
| a Python command built with `+` | the left side starts with the program | 5 lines: app_version.py:87, 92, 222, 227, live-collect.py:78; write `[*incus(), ...]` |
| `eval` | the code, or what its variables hold when it is only variables, mentions the program | 1: capabilities/samba/module.nix:157, a `for cmd in ...` loop whose name holds program text in other files; call the three commands without `eval` |
| `trap` | the same | 0 |
| an assignment whose value begins with the program and goes on | always, also as plain text | 1: dns.sh:55, `mine=" incus arcane ... "`, a list of DNS names and no command (a false positive); put another name first |
| a here document fed to a shell of the host | it mentions the program | 0 |
| a Python list extended later (`+=`, `append`, `extend`) | it starts with the program | 0 |
| Python `shell=True`, `os.system`; code for a shell in a list | the text is not a constant, or it mentions the program | 0 |
| a URL of the API | not a constant, f-string or % format, in a file that names the socket or with a written-out `/1.0` | 0 |
| a function that hands on with `shift`, `local` or `"${@:N}"` | its arguments can be the subcommand (`dynamic` at the definition) | 0; the one function with `shift`, `in_ct`, fixes `exec` |
| a stop word that can reach an unfollowed place inside an instance | in the command's words, in what their variables and arrays hold, in the pipe, or in a call of a function that passes its arguments in | 0 |

The last row replaces the following of variables, arrays, defaults, pipes and the arguments of such functions. It is coarse: the word in
printed text refuses too. Two forms stay followed, because refusing them would cost more than the code saves. A variable later run with
`bash -c "$name"` has 8 places (recipes/_lib.sh:156, 227, 246, 248, 281, 290, _media.sh:27, 80: `wait_address` and `probe`, which only
read); refusing it would turn two shell snippets that `spin` runs into functions or script files. A forwarding function may name another one
(`dx` calls `inc`, docker.sh:841), which takes one short loop. A variable of a variable that holds the program, and an array that holds only
the program, occur nowhere on develop; refusing them would take about as much code as following them.

**Step W2** (2026-11-29, no lock added, not run on a server). No `unreadable` finding is left: the 7
places above are written so that they are read (`[*incus(), ...]`; the lookups of `hs-nss-warm` go through a function instead of `eval`,
tests/nss-warm.sh; dns.sh lists `arcane` first). 6 more had come with the lock library: stop-word refusals in docker-registry-change.sh,
lib/docker-auth.sh, manage-users.sh (2), pkg-bundle.sh and recipes/_media.sh with no stop word behind them. A name that a file does not
assign is looked up in all files, and over `name` and `seq` of unrelated files this reached the local `pattern` of `ilock_has_stop_word`,
which holds the stop words. That local is now `ilock_stop_re`; the six files are unchanged. The same chain made 9 stop-word findings in
testlab.sh, gone too. A generic variable name for text that holds the stop words brings such findings back.
On the tree with W2 and the definitions above: 96 findings, 95 not locked (91 `change`: the 90 of the table and unlock.sh:56; the 4 `dynamic`
volume changes; the locked one is the `dynamic` of `ict`), no `unreadable`, and 12 `outside-rule` entries.

**What the scanner cannot see in the text** (its docstring has the full list). Code built as text at run time that does not name the
program, run by `eval`, `trap`, `... | bash` or `bash -c "$text"`: `eval "$(build)"` gives no finding, and no scan of the text can. A
program name built at run time or taken from a parameter. A command kept in a variable that does not begin with the program
(`x="timeout 5 incus stop"`, then `$x`) or is put there by `read` or `printf -v`. A stop word that is built from parts, comes from a file or
stands in an array of another file. A unit of `systemctl` that is read from a file or taken from a parameter: the scanner sees a unit
that is written out, as a pattern, or assigned in the same file to the variables, arrays and `for` items it names (in Python only a list that
starts with `systemctl`). So it does not see the loop of `hs unlock` over /etc/hs/unlock-units (unlock.sh:53) or `hs job stop <unit>`
(jobs.sh:217). So a run with no finding does not prove that the code holds no change.

**Compared with a plain grep** (without scripts/dev; raw lines: program name, options, change word): 99 lines against the scanner's 82. The 17 extra ones are 5
comments (capabilities/incus/module.nix:73, backup.sh:513 and 1112, health-check.sh:430, storage-incident.sh:22) and 12 printed texts or
patterns (config-change.sh:219; create-share.sh:31, 145; mac.sh:32; manage-ct.sh:96, 369, 449; share-change.sh:291; share-delete.sh:57;
storage-incident.sh:464, 487; testlab.sh:379). The scanner finds no line the grep misses. A second grep for a program name followed by a variable
finds only the three forwarding definitions `inc()` (backup.sh, docker.sh) and `incus_bin()` (manage-pool.sh). The other files that name the
program (among them apps-change, apps-remove, cleanup, ct-access, ct-guided, ct-pools, ct-update-all, dc-cert, dc-change, dns, docker-setup,
gateway-setup, health-check, manage-pool, net-ip, pkg-fit, pool-record, ports, rebuild, services and zoraxy) hold no change of their own; several
reach one through another script (below).

**`incus exec`:** no command that was read, in core or recipes, reboots or stops an instance (`exec-stop`: none; a grep for reboot, poweroff,
shutdown, halt, telinit and sysrq found none inside an exec). The snippets given to `in_ct` are not parsed any more: no call of it holds a
stop word. Outside the rule, because the command is not written out where the scanner reads it:
- typed by a person or passed in by a caller: ct-access.sh:24 (`hs ct <name> exec ...`), lib/ask.sh:93, manage-users.sh:88 and :96
  (`"$@"` inside `with_password` and `on_dc_t`), recipes/_lib.sh:105 (`$snippet` of `in_ct`);
- held in a variable or array: manage-users.sh:223 (the samba-tool array), docker-app-change.sh:561 and lib/docker-auth.sh:106
  (`$DOCKER_AUTH_LOGIN`), docker-registry-change.sh:72 (`$LOGIN_TEST`), backup.sh:500 (each line of a dump file, `sh -c "$cmd"`);
- a pipe: docker.sh:469 (`manager_prepare | ... -- bash`). In the recipes: recipes/jellyfin/run.sh:159 (`$ffmpeg`).
Since "Step W2" the command of app_version.py:222 (from package.toml) is one of them too, the 12th entry.
Not seen: a script an instance runs from its own disk, which includes the instance's own `update` command (`manage-ct.sh --update`,
:314-315), and an interactive shell (ct-access.sh `shell`, the web terminal).

**Changes made without the client** (the scanner sees only a `systemctl` on the three units, as far as said above):
- `systemctl start incus.service` starts the instances. incusd restores them before it reports ready (Incus branch stable-6.0,
  cmd/incusd/daemon.go: `instancesStart` before `waitReady.Cancel`), and the unit's `ExecStartPost` is `incusd waitready` (nixpkgs pin 5b31ff9).
  incus-startup.service is `Type=oneshot` with `RemainAfterExit=true`, and its start script exits at once when incus.service is active. So in
  `hs unlock` the instances start in the unit loop (unlock.sh:50-53; `incus.service` is in /etc/hs/unlock-units), not at unlock.sh:56. The
  socket (incus.socket) also starts the daemon at the first client call. Not verified on hardware, and the installed Incus version was not
  compared with the branch read.
- The same daemon start happens when a rebuild or update restarts incus.service. Shutdown and reboot (system-change, power, ups) stop all
  instances through incus-startup's `incusd shutdown`. incusd also takes the scheduled snapshots, and the nixpkgs unit incus-preseed rewrites
  profiles, pools and the internal network.

**Nix units:** the incus lines in capabilities/*.nix and configuration.nix are the preseed, ordering, groups and conditions; no unit script runs
the client. Units that reach a change through a script: hs-mac (mac.sh, every instance, 03:30), hs-backup-drill-ct (drill instance),
hs-health-check (storage-incident pause), hs-apps-autoupdate (snapshot, recipe, restore), hs-testlab-nightly, and the jobs hs-web starts. Of
these timers only hs-testlab-nightly sets `HS_CALLER=timer`: a rule "timers wait" keyed on it does not reach the others. hs-unlock (`--boot`)
opens disks and starts no unit; hs-remote-mount, hs-sync-shares and hs-backup (`now`, `report`) change no instance.

**Python, Rust, web:** Python outside scripts/dev runs `list`, `monitor` and `exec` only; web_vmconsole.py uses the socket for GET and the console POST.
app_autoupdate.py changes instances through manage-ct.sh and `hs recipe`, as separate processes (no lock would last from its snapshot to its
restore). Rust (system/incus.rs) only runs `list -f json`. web/src calls the API only. vps, installer, pkgs and sdk hold no match.

**One instance held, more needed.** No path from a one-instance writer to something that needs all instances was found: manage-ct.sh --create
and recipes/_lib.sh:181 call mac.sh with that one name; hs-mac and `pin-macs` of the web run it for all. Paths that reach a second instance:
- apps-remove.sh and apps-recover.sh -> created_remove_all -> share-delete.sh, which detaches the share from every instance that has it and may
  take the bulk lock.
- recipes: pelican (panel and wings); recipes/_media.sh:78 -> docker.sh mount (instance docker).
- docker-app-change.sh:802 and docker.sh:1003 call `ct-change.sh start docker snapshot`, which only starts a job and returns. With the lock in
  manage-ct.sh that job is refused while the caller (or anyone) holds `docker`, or the caller's next change is refused while the job holds it.
  The caller sees only that the job started, so a refused snapshot goes unnoticed. Already today nothing waits for that snapshot to finish.
- ct-change.sh apply-create runs `--create` and each `--add-storage` as separate processes: another command can get between them.

**Where non-waiting locks would be worse than today** (today there is no instance lock, and the share commands wait 600 s for the bulk lock):
- manage-shares.sh rename: the device change (:312) comes after the folder and the Samba share are renamed. A refusal there leaves mounts on the
  old path. Every instance lock must be taken after the bulk lock (:275) and before the first change.
- share-delete.sh: a refusal in the loop at :75 leaves some mounts detached. The same: all locks before the first removal. If it then keeps them
  while it calls manage-shares.sh --rename (:85), that script's bulk wait (:275) happens under instance locks, where "-n while holding" refuses
  what waits today, after the mounts are gone.
- apps-remove and apps-recover, if one lock covered all of created_remove_all: share-delete's bulk wait would become a refusal.
- mac.sh over all instances (`set -e`): one busy instance must not end the nightly run for the rest.
- A restore or rollback (backup.sh:1551-1558, app_autoupdate.py) must not be refused between its steps.
- No recipe script and nothing an install was seen to call takes the bulk lock.

**Long-lived children while holding a lock:** no writer above was found to start a host process that outlives it. `spin` waits for its child;
health-check.sh:460 starts `backup.sh now &` but would hold no instance lock; the `&` in the paperclip and steamos recipes runs inside the
instance. bulk-mount.sh starts mergerfs, which stays and would inherit open lock files: it matters if share-cache.sh (:167, :186) came to hold
the locks of its users across the switch.

**Other repositories** (local copies, may be behind). Recipes 9f7cf93 (2026-11-21), scanned together with core's recipes/_lib.sh and
_media.sh (without them `in_ct` is unknown): 24 changes in the run.sh of claude-vm, domain, homeassistant, jellyfin, monitoring, pelican,
qbittorrent, steamos and sunshine, nothing refused and no `exec-stop` (2 `outside-rule` entries: jellyfin above and core's _lib.sh:105); a grep differs only by monitoring/run.sh:71-72 (server settings) and a quoted
pattern in tests/steamos.sh:20. Extensions e79dd1a (2026-11-20): nothing found in its shell and Python files; extension code may call `incus`
directly (the permission text in lib/pkg_protocol.py says it is not blocked), and packages of other people are outside any scan.

**What the planned rule does not fit yet** (for the lock PRs): "every change has `ilock` on its command" together with "an install or
manage-ct.sh holds the lock for the whole run" means each line is wrapped although the lock is held; and manage-ct.sh `run` prints its arguments
in a dry run, which ct-change.sh turns into the plan, so `run ilock ... -- incus ...` would change that output and `ilock ... -- run ...` would
lock during a plan.

**Step W7** (2026-11-30, `hs unlock`; ADR 0038 JR25 and JR35; not run on a server). The tables and counts above are of their date and keep
their line numbers. This corrects them for unlock: no unit of Incus is started by the loop over /etc/hs/unlock-units any more (the loop
skips incus.service, incus.socket and incus-startup.service), and the former finding `systemctl start incus-startup.service` is gone. One
call, `systemctl start incus.service incus-startup.service`, written out, runs under `ilock_all --wait 60 --try`, and the scanner reads it
as locked. With both units active unlock takes no lock. The order of the two units in that one call rests on `After=incus.service` of
incus-startup in nixpkgs, which the repository does not verify; that the start of incus.service also pulls incus.socket and incus-preseed is
not verified either, and when the preseed runs (before or after the lock is free) is not known. When the lock stays taken, unlock starts
nothing of Incus, and with winbind in the unit list no winbind (JR35: with Incus off nothing can say where the domain controller is).
`wait_dc` is skipped then, also after a start that failed. After such a start `incus_switch_off` runs under the same hold: it writes the
block `/run/hs/incus-off`, then `systemctl stop incus.service`, then (only if that worked) `systemctl stop incus.socket`, then
`reset-failed` of the three units. `incusMayStart` in capabilities/incus/module.nix gives the three units two `ConditionPathExists` (a
list: one line each, both must hold; scripts/dev/nix-matrix.sh variant incus-block evaluates the unit files). Without the block a request
queued during the first stop (up to 30 s; live-collect asks by itself) wakes the daemon after it, which starts the instances, and the
socket's stop then runs `incusd shutdown` on them. Why the block closes it, read in systemd v260.5 (the version of the pin), src/core: the
socket does not watch for connections while a job of the service is queued (`socket_trigger_notify` in socket.c); `unit_start` (unit.c)
puts a start off while a unit is deactivating and tests the conditions when it runs; it does not test them for a unit that is activating,
which an automatic restart is, and the explicit stop replaces that restart. A skipped start leaves the connection waiting, so the socket
triggers again, throttled by its poll limit, until it is stopped; a socket that failed by itself does not pull incus-startup down
(`Requires=` has no retroactive stop, unit-dependency-atom.c). Every start under the lock removes the block first, then `reset-failed`
(now only there), then the start: with the block systemd would skip the start and report success. Only `hs unlock` starts the Incus
units by `systemctl`; a boot has a new /run. What switches takes the block away with `incus_unblock_for_switch` (lib/locked.sh), after
`ilock_hold_for_switch` and right before `nixos-rebuild switch`: rebuild.sh (after its checks, and in the --verbose path unless the
options say --dry-run or --help; hs update, the package bundle and a blueprint rebuild through it) and `hs system rollback` (after the
question). Nothing puts it back. That a switch starts the three units also when none of them changed: switch-to-configuration-ng at the
pin (pkgs/by-name/sw/switch-to-configuration-ng/src/main.rs) puts every active target on its start list; systemd v260.5
(transaction.c) adds start jobs for what a target wants whatever the target's state and drops only redundant ones; the target's own job
is ordered after what it wants (`unit_add_default_target_dependency`), and the switch waits for its jobs, so the starts end while the
lock is held. The three are wanted by multi-user.target and sockets.target (nix-matrix incus-block). Read, not seen on a server.
Before writing the block,
`incus_knows_block` reads `systemctl cat` of the three units: with a unit that lacks the line (a build from before it), or when the file
cannot be written, nothing is stopped. The topics are counted up afterwards as before (`live_refresh`); with Incus off, a request
that this prompts finds no socket. Read on 2026-11-30, **not seen on a server**: nixpkgs at the pin of config/nixpkgs-pin.toml
(5b31ff946309736077f0c4ee23bb85d0a0a1c181), nixos/modules/virtualisation/incus.nix and pkgs/by-name/in/incus/lts.nix, and Incus tag
v7.0.2, which that package builds (the stable-6.0 read in the inventory above is not the version of the pin), cmd/incusd/daemon.go,
main_daemon.go, main_activateifneeded.go and instances.go; the patches nixpkgs applies were not read, and a server follows the channel, so
it can run another version. From these: incus.service and incus-startup.service require incus.socket; incus.service has
`Restart=on-failure`, `KillMode=process`, no `ExecStop` (soft restart, the default) and `TimeoutStopSec=30s`; on SIGTERM the daemon
stops no instance (only SIGPWR does, which `incusd shutdown` of incus-startup asks for, and its stop script calls it only while
incus.service is active); the start script of incus-startup runs `incusd activateifneeded` when the service is not active, which can wake
the daemon through the socket. That systemd stops the units that require the socket when it is stopped, and orders the stops against
`After=`, is its documented behaviour and was not read in its source. One call stopping both units would run `incusd shutdown` with the
daemon active. Instances left running have no daemon, and at a shutdown incus-startup is not active, so nothing stops them cleanly.
`hs unlock` on a server with encrypted ZFS only used to end at "No encrypted disk or pool found." once the pools were open, so no second
run started anything (found while building the switch-off); it now goes on when there is no LUKS device, there is an encrypted ZFS root
(`zfs_encrypted`: without encryption the encryption root is "-"), none is locked, and Incus is in the unit list and not running; with a
configured vault that is not open it is refused. It also needs /run/hs/storage-locked to be absent: with recorded LUKS disks unplugged
the boot marks the storage locked although nothing LUKS is found, and that run behaves as before. A server without encryption ends as
before. While the start and the switch-off run, `unstoppable` in unlock.sh
ignores INT, HUP and PIPE (ignored, not trapped, so `systemctl` inherits it) and then sends all output to /dev/null when its closing line
cannot be written. For that, `spin` of ui.sh installs no INT trap with `SPIN_INT_IGNORED=1`, and it returns the status of the command also
when its result line cannot be written (before, a gone terminal made a successful step return 1). Not verified on a server: that the real
`systemctl` keeps INT ignored, and what `sudo` (with its own pseudo terminal) does to the command when the SSH connection drops. TERM and KILL
are not covered. web-serve.py (`parse_unlock`) reads the warn lines `Incus and the instances were not started: <who>` and `The start of Incus
failed. ...` (switched off, or may still start) for the answer of POST /api/unlock; the 60 s count within the 180 s that the web gives the whole unlock. `--boot` and `--alarm` moved to
scripts/unlock-boot.sh: the switch check (scripts/dev/switch_units.py) reads every script that a unit started by a switch names, and
unlock.sh now waits for a lock. tests/unlock-order.sh; its exclusion cases need the real flock. Not covered: another program or unit that
starts Incus, and the boot with a key file, where systemd starts Incus without `hs unlock`.

**Steps W11 and W12** (2026-12-01, recipes; ADR 0038 JR25, JR31, JR34 and JR36; not run on a server). The tables and counts above are of
their date. The 14 plain changes in scripts/recipes/_lib.sh run through `ict` (the two in the `bash -c` text of ct_tailscale through
`bash lib/ilock.sh ict`). `recipe_take` is called at the entry of ensure_container, fixed_address, wait_internet, nvidia_gpu, ct_tailscale,
internal_link, media_storage (`$ct`), media_storage_docker and recipe_runtime for `RUNS=docker` (`docker`), with the name of that call:
a recipe may switch `$ct` (media_notify_conf takes none: it only queries, runs inside and pushes files). It uses `ilock_hold --try` and
words the refusal itself (`instance.busy`; the library's late take would say `instance.lock-order`). It takes nothing with `--dry-run` or
`--check` among the arguments the recipe had when it sourced _lib.sh. `recipe_instances` is the same call for a recipe that wants a set at
once; there is no separate record of a set. `recipe_rebuild` releases only the entries this process took (`recipe_taken`), because
rebuild.sh refuses a caller that holds one instance. apps-change.sh takes no instance lock: each recipe phase is a job of its own, which
a lock of the parent job would refuse. The blueprint's Docker step runs `docker.sh enable` as a child and no recipe, so it works under the
blueprint's hold. Open as before: a refusal of a recipe at a terminal prints the lines of refuse_code (as `hs backup restore ct` does;
docker.sh and the switch commands show a person one failure line), and the record of a job gets no code from it, because only the job's own
top script records one (refuse-code.sh). Not converted: manage-ct.sh and the other writers; raw changes inside a recipe are covered only
after a helper took that instance. Tests: tests/recipe-lock.sh (helpers) and, with `hold_recipe` of tests/lib.sh, a case in the test of
each command that takes a lock; all of those need the real flock.

**Step W13** (2026-12-01, `hs ct`; ADR 0038 JR37; not run on a server). manage-ct.sh is converted (so "Not converted" above no longer
holds for it): its changes go through `ict`, and `run` prints `incus` for `ict`, because ct-change.sh reads the dry run's lines. Two takes,
both `ilock_hold` in the main shell and never with --dry-run: in `--create` after the options, and one for all changing words of an existing
instance, before the first `incus info` (a delete is therefore locked while it asks for the name). A word that `ilock_valid_name` rejects
is not locked before `incus info`, so an instance that does not exist is answered as before, and is refused after it. `refuse_terminal` as
in docker.sh: without `HS_CALLER` a person gets one failure line. ct-change.sh: `start` runs `ilock --wait 0 <name> -- true` before
`hs_job` for every action but update-all (the background offer of ct-update-all.sh at a terminal checks nothing either: owner decision
of 2026-12-01, ADR 0038 JR37); `apply-create` holds the new name itself, because `--create` and each `--add-storage` are runs
of their own. ct-update-all.sh takes each container itself (`ilock --try`) around `update_one`, which manage-ct.sh inherits: its snapshot
column compares the list before and after a run, so outside the lock it could name a snapshot that the holder of a busy container made
meanwhile. `update_one` runs inside `ilock`, so it must not use the names of that function's locals (`rc`, `mine`, `argv`). In `long_guard`
(lib/hs.sh) a row of manage-ct.sh (only `ct <ct> update` is long) is checked after the yes, before `hs_job`. `run` prints the word incus
itself: in a variable, instance_lock_scan.py takes that variable for a program name. create-share.sh and mac.sh, which manage-ct.sh starts, inherit
the lock and do not take or check it yet; manage-ct.sh takes no storage lock, and create-share.sh none either. If one of them ever takes
the storage lock, it would come after an instance lock, against the order of JR10. A change through `ict` needs /proc/self/fdinfo, so on
Git Bash the tests that make one run only with the real flock; tests/ct-instance-lock.sh is Linux only.

# Backup and recovery

How the server is backed up, how to get files and containers back, and how to build the server again after a disk or the whole machine is
gone. A backup is a second, separate copy: snapshots and parity on the same disks protect against a failed disk, not against a folder
you deleted by mistake.

## Before you start
- A server installed with [Install](install.md), logged in as `admin` with `sudo`.
- A spare disk for the backup, **not** the system disk or a pool disk. It is erased.
- A password manager, and a second place for paper copies. Two secrets belong there and nowhere else: the **backup password** and the
  **passphrase of the vault and the encrypted disks** ([Encryption and vault](encryption-and-vault.md)). Neither is in the backup, on
  purpose. Without the backup password the backup is worthless; without the passphrase the vault and encrypted disks are unreadable.

## What is backed up
`hs backup` uses restic on a plain ext4 disk labelled `backup`. The disk is mounted only while a command needs it. The repository is
encrypted with its own password. It runs every night at 04:00.

| In the backup | Not in the backup |
| --- | --- |
| shares, but only the ones you switch on (see below), tag `shares` | the backup password and the vault passphrase |
| host files, tag `host`: `machine.toml`, `hardware-configuration.nix`, `/var/lib/hs`, the SSH host keys, the Samba domain-member secrets, an inventory of containers, profiles, networks and disks | the operating system: it comes from the repository with `hs rebuild` |
| containers and VMs you switch on, tag `ct:<name>` | shares and containers you switched off |
| file volumes attached to an instance in the backup, tag `volume:<pool>:<volume>` | block volumes (a VM's extra disk) and volumes you switched off |
| the domain controller, if you run one, with Samba's own backup | accounts in outside services (Cloudflare, Tailscale, the router) |
| | the upload cache and game server backups (they are backups already) |

The pool disks are mounted under `/var/lib/hs`, which the host backup includes; `hs backup` excludes them explicitly, so the whole array
never ends up in the host snapshot.

The databases `state.db` (the measurements) and `history.db` (events, job records and their daily totals, once you moved them with
`hs history move`) are written while the backup runs, and a copy of their files can be a file that is no database. So `hs backup now` makes a
whole copy of each with SQLite's own copy and puts the copies in the host snapshot under `/var/lib/hs/backup-db`, and leaves the live files out
of it. If a copy cannot be made, the run says so and the live file goes in as before. To put one back, restore the host snapshot into a folder, stop the
services that use the databases (`sudo systemctl stop hobnixd hs-web hobnix-web`), then run
`sudo hs history restore history.db --from <folder>/var/lib/hs/backup-db` (or `state.db`). The command checks the copy (whole, WAL mode, the right
tables, a schema of this release), shows what it will do and asks you to type the name of the database. The file it replaces is not deleted: it stays
beside it as `history.db.before-restore-<time>`. Start the services again afterwards. Not tested on hardware yet.

A new share starts **out** of the backup so large replaceable data (films, downloads) does not fill the disk. Set `backupNewShares =
true` in `machine.toml` to change that default. A container that an app recipe sets up is put into the backup by default; `hs config set backupNewInstances false` turns that off (then use `hs backup ct <name> on`). Retention is 7 daily, 4 weekly and 6 monthly snapshots.

## Set up the backup disk
Look at the disks first. **The chosen disk is erased.**

```bash
lsblk -o NAME,SIZE,MODEL,FSTYPE
```

Make it the backup disk. Without a device the free disks are listed to pick from; `--dry-run` shows the plan. You type `backup` to
confirm. At the end the **password is shown once**.

```bash
sudo hs backup init /dev/sdX
```

**Copy the password into your password manager now.** Then choose what goes into the backup:

```bash
sudo hs backup photos on
sudo hs backup ct radarr on
```

`hs backup <share> on|off` switches a share, `hs backup ct <name> on|off` a container (it has to be running) or a VM. Run the first
backup and look at the state:

```bash
sudo hs backup now
hs backup status
```

From then on it runs by itself each night. A push message arrives when a run fails, when the last good run is older than 36 hours or
when the backup disk is 85 % full. `hs backup status` shows what is in the backup, how big it is, how old, and whether the chosen
shares fit on the disk (sizes are measured overnight).

## Restore files
Files come back to a separate folder, **never over the live copy**. By default that is the share `restored`; create it once.

```bash
hs backup list
hs backup find invoice.pdf
sudo hs share add restored
sudo hs backup restore latest /bulk/shares/photos/2024 --to /bulk/shares/restored
```

The full original path appears below the target. Use `--tag ct:<name>` for a container and `--tag host` for the server settings. For a
single share without typing paths: `sudo hs share <share> restore`.

To look through the whole backup from a computer, read-only, as the share `backup-browse` (administrators only):

```bash
sudo hs backup browse
sudo hs backup browse --off
```

## Back up and restore only the settings
The host snapshot (tag `host`, made by every `hs backup now`) holds `machine.toml`, `machine.nix`, `hardware-configuration.nix`, `/var/lib/hs`,
the SSH host keys and the Samba secrets. To get just your settings back on a running server, for example after a bad edit, use
`hs backup config`. Not tested on hardware yet.

1. **List the host snapshots.** Each line shows which settings files that snapshot holds.

   ```bash
   hs backup config
   ```

2. **Look at the plan.** `--dry-run` compares the snapshot with the live files and prints `new` or `changed` per file, never the contents.
   Nothing is changed. `latest` is the default; you can name a snapshot id instead.

   ```bash
   sudo hs backup config restore --dry-run
   ```

3. **Put the files back.** You type the file name `machine.toml` to confirm. Every file that is replaced is first copied to
   `<file>.before-restore-<date>-<time>` next to it. Without a terminal the command refuses unless you add `--yes`.

   ```bash
   sudo hs backup config restore
   ```

4. **Apply the settings.** The command does not rebuild for you.

   ```bash
   sudo hs rebuild
   ```

It never touches `hardware-configuration.nix`, the SSH host keys, Samba, disks, pools or the network. `--with-state` also puts back the
files of `/var/lib/hs`, except the backup password and the files that describe this server's disks (`disks`, `vault-uuid`, `luks-uuids`).

What the settings backup holds and what it leaves out:

| In the host snapshot | Put back by `hs backup config restore` |
| --- | --- |
| `/etc/nixos/vendor` (the Nix code of installed capability packages and its lock) | yes, so a rebuild on a fresh install needs no GitHub. The package copies themselves are in `/var/lib/hs/packages`: `--from-disk` brings them. Not tested on hardware yet. |
| `machine.toml`, `machine.nix` | yes |
| `/var/lib/hs` (your server's state files) | only with `--with-state` |
| `hardware-configuration.nix`, SSH host keys, Samba secrets, gateway certificate keys | no (restore them by hand, see the disaster recovery runbook below) |
| the backup password (`restic-password`) | never: it is not in the snapshot, keep it in your password manager |
| `disks`, `vault-uuid`, `luks-uuids` | never: they describe this server's disks |

Secrets are never printed: the plan shows file names only. If the vault is open when the backup runs, its secrets are part of the host
snapshot; a restore does not write through the links into the vault.

To check that the restore worked, run `sudo hs backup config restore --dry-run` again. It says "Already identical".

**On a clean install** there is no backup password and no `hs` data yet. Use `--from-disk` with the device of the backup disk. It needs
only that disk and the passphrase:

```bash
sudo hs backup config restore --from-disk /dev/disk/by-label/backup --dry-run
```

```bash
sudo hs backup config restore --from-disk /dev/disk/by-label/backup
```

- The disk is mounted **read-only** and unmounted again. Nothing is written to it.
- The passphrase (the restic password from your password manager) is typed at a hidden prompt, never given as an argument or in the
  environment, and never written to `/var/lib/hs`. The command refuses without a terminal.
- The plan comes first (`--dry-run` stops there). You type `machine.toml` to confirm, as above, and every replaced file is kept as
  `<file>.before-restore-<date>-<time>`.
- `/var/lib/hs` comes back as with `--with-state`: not the backup password, `disks`, `vault-uuid` or `luks-uuids`.
- The **SSH host keys** come back only after you type `ssh host keys`; then your computers do not warn about a "new server". With `--yes` they
  are skipped. Without the typed line the new server keeps its own keys.
- The **Samba secrets** come back only with `--with-samba`.
- `hardware-configuration.nix` is never restored: generate it again (`nixos-generate-config`).

Not tested on hardware yet.

## Give space back
When the backup disk is full, or a run ended with "no space left":

```bash
sudo hs backup prune --dry-run
sudo hs backup prune
```

It deletes the leftovers of a run that ran out of space, clears stale locks, applies the retention and prunes. The nightly run prunes
only on Sundays, so this is the way to free space at once. `--dry-run` only shows what would go. Without it the command shows the plan
(the free space, the leftovers, the snapshots the retention would forget) and asks you to type the name of the backup disk (for example
`sdc`) before it deletes anything; it then offers to run as a background job. In the web interface the Free space action asks for the
same name. `hs backup verify` checks part of the stored data.

## A second copy outside the house
The backup disk usually sits in the same case as the server: fire, theft or a power surge takes both. Add a second repository: a cloud
bucket (S3-compatible), a restic REST server, another computer over SFTP, or a folder on another disk (which you can carry away).
In the web interface use Backup > Set up off-site copy; on the server pick the kind and `hs` asks for its fields and writes the restic
address itself:

```bash
sudo hs backup offsite set --kind s3 --endpoint s3.example.org --bucket my-bucket --prefix hobnix   # asks for the access key id and the secret key
sudo hs backup offsite set --kind rest --url https://nas.example:8000/hobnix --user bob           # asks for the password
sudo hs backup offsite set --kind sftp --host nas.example --user bob --path /backups/hobnix
sudo hs backup offsite set --kind folder --path /mnt/offsite-disk/hobnix
sudo hs backup offsite set b2:my-bucket:homeserver                                                 # a typed restic address stays possible
sudo hs backup offsite now
sudo hs backup offsite off
```

Where the secrets go: the address is in `/var/lib/hs/backup-offsite.repo` (restic reads it with `--repository-file`); S3 keys are in
`/var/lib/hs/backup-offsite.credentials`, which restic reads by path; a REST password is part of the address in the repository file. All
are root-only (mode 0600) and live inside the vault when there is one. You type them at the prompt (or the web form sends them on standard
input); they are never part of a command line. SFTP logs in with the ssh key of root on the server (put it on the target first), because
restic cannot hand a password to ssh. Kinds that restic reads only from the environment (B2, Azure, Google) keep using
`/var/lib/hs/backup-offsite.env` (`KEY=VALUE` lines, never run as shell); `hs backup offsite migrate` turns S3 keys in an old env file into the
credentials file.

**A new off-site repository gets its own password**, different from the backup disk's. It is shown once when the repository is created:
write it down and keep it with the address in your password manager. A repository that existed before keeps the password it has.

**Old backups there:** for S3, SFTP and a folder, every nightly run forgets what is older than 7 daily, 4 weekly and 6 monthly backups and
prunes on Sundays. A REST server is expected to run `rest-server --append-only`, so this server cannot delete there; the target prunes
itself (run `restic forget --prune` with the same rule on the target, from a timer). Setting up such a target is not part of Hobnix yet.

Read from it with the same commands: `hs backup list|find|restore|drill --repo offsite`.

### A rotating disk as the off-site copy

A second disk, labelled `backup-offsite`, that you swap by hand (one at your home, one elsewhere) is a folder target. It is never offered as a free
disk and the nightly run never copies to it; a person starts every copy.

```bash
sudo hs backup offsite set --kind folder --path /mnt/backup-offsite/restic     # once, with the disk plugged in (it is mounted for the command only)
sudo hs backup offsite now                                                      # every time you swap: mounts the disk, copies, unmounts
hs expiry list                                                                  # offline-backup-disk: the date of the next swap
```

The routine: plug the disk in. The server sends the message "plugged in: copy now?" and does nothing else. Run `hs backup offsite now` (or press
the button on the Backup page), wait for "Copied", take the disk out and keep it elsewhere. After each copy the `hs expiry` entry
`offline-backup-disk` moves to today plus `offsiteDiskDays` days (default 30; `hs config set offsiteDiskDays 14`). The health check warns 30 and
7 days before that date, so a disk that was never swapped shows up as a problem. A disk that is not plugged in gives "not plugged in" and the date
stays. Not tested on hardware yet.

Not tested on hardware yet.

## Databases and VMs
A running database cannot be backed up by copying its files. Each container has a dump description, `/var/lib/hs/backup-dump/<container>`,
with one command per line (blank lines and lines starting with `#` are ignored); the backup runs each command inside the container and
stores its output next to the files. The recipes `immich`, `synapse`, `authentik`, `arr` and `seerr` set this up themselves with the
helper `hs-dump`. For your own application add a line:

```bash
hs-dump postgres <container> <database>
hs-dump postgres-compose <container> <folder> <service> <user> <database>
hs-dump sqlite <container> <file>...
hs-dump sqlite-tree <container> <folder>
```

To restore, put a `.pgdump` back with `pg_restore -d <database>` (inside the Docker Compose service:
`docker compose exec -T <service> pg_restore -U <user> -d <database> < file`), and copy SQLite files back into place while the
application is stopped.

### Volumes attached to an instance
A volume you attach with `hs ct <name> storage add fast <volume> /data` lives outside the instance's own files, so the instance's
backup does not hold it. These commands show and change what the backup does with each volume:

```bash
hs backup volumes
hs backup volume <pool>/<volume> off
hs backup volume <pool>/<volume> on
```

A volume is **in** the backup when it is a file volume (content type `filesystem`) and one of these is true, checked in this order:

1. you did not switch it off (a switched-off volume is always left out);
2. it is attached to an instance that is in the backup (also through a profile; the domain controller counts only when it is in
   the backup list);
3. or it was in the backup before: it stays in after you detach it or after its instance leaves the backup, until you switch it off.

Everything else is **left out** (not attached, or attached only to instances that are not in the backup) or **not covered**: block
volumes (a VM's extra disk) and ISO volumes are not backed up. A volume that was in the backup and no longer exists in Incus is
**missing**: the run fails and names it until you run `hs backup volume <pool>/<volume> off`.

The backup makes an Incus snapshot of the volume (called `hs-backup`), mounts it read only under `/run/hs/backup-volumes/<pool>/<volume>`,
saves it with restic and removes snapshot and mount again. It reads the snapshot, so a stopped instance is covered too. Each volume has
its own tags, `volume` and `volume:<pool>:<volume>`, and never `ct:<name>`; retention is the same 7 daily, 4 weekly and 6 monthly per
volume. A volume that cannot be read (snapshot, mount, restic, name, storage type) makes the whole run fail and is named in the output.
The backup is crash-consistent: a database on a volume is not dumped first. Only the storage types `zfs` and `dir` are supported.

To get one file back by hand:

```bash
sudo hs backup restore latest /run/hs/backup-volumes/<pool>/<volume>/<path> --tag volume:<pool>:<volume> --to /bulk/shares/restored
```

Not tested on hardware yet. File owners may be shifted by Incus' user id mapping: not checked yet.

To get a whole volume back, restore it into a **new** volume of the same pool. The command never writes into an existing volume and
does not touch the original or the instance it belongs to:

```bash
sudo hs backup volume <pool>/<volume> restore
sudo hs backup volume <pool>/<volume> restore <snapshot> --as <new-name>
sudo hs backup volume <pool>/<volume> restore --repo offsite
```

It reads the newest backup with the tag `volume:<pool>:<volume>` (or the snapshot id you give; a `ct:` backup is never taken), shows
the plan (the backup, its time, the new volume) and asks you to type the name of the new volume. The new volume is called
`<volume>-restored-<YYYYMMDD>` (with a counter when that is taken) unless you give `--as`. The command makes the volume with Incus,
mounts it on the server, lets restic restore into it, and unmounts it. If a step fails after the volume was made, it is unmounted and
removed again when it is empty or only partly filled, and the output says which step failed. Then attach the new volume yourself,
for example `hs ct <instance> storage add fast <new-name> <path> -s <pool>`.

Not tested on hardware yet. Files come back with the numeric owners they had in the backup (restic's default, as root). Incus shifts user
ids for an instance, so check the owners before you rely on the volume. Block volumes are not backed up and cannot be restored this way.

### Back up only parts of an instance
By default an instance is backed up as a whole. For one with a lot of replaceable data, or an app that says in its manifest
(`[app.backup] mode = "paths"`) where its data lives, only chosen paths go into the backup. The choice is the rule file
`/var/lib/hs/backup-rules/<instance>`: lines `include <absolute path in the instance>` and `exclude <restic pattern>` (a pattern that starts
with `/` is read from the instance's root; no `!`). No file means the whole instance. A recipe writes the file once when it is set up; if the
file exists already it is left alone, so your edit wins.

```bash
hs backup ct <name> paths              # what is in and what is out, with sizes
hs backup ct <name> include /var/lib/app
hs backup ct <name> exclude '*.tmp'
hs backup ct <name> reset              # the whole instance again (reset <path> forgets one rule)
```

The nightly run then saves only those paths, tagged `ct:<name>` and `partial`; the database dump files (`/var/backups/hs`) are always part
of it. A partial backup **holds** the chosen paths and the dump files, nothing else. It **gives back** those paths only: the instance
cannot boot from it.

```bash
hs backup restore ct <name> --dry-run   # the plan: what runs, which paths come back
hs backup restore ct <name>             # you type the instance name; it offers a background job
```

The restore of a partial instance does two things, in this order: it runs the recipe of the app again from its package (that creates the
instance, installs the app and connects it to this server; `--recipe <app>` names the app when it is not called like the instance), then
it stops the app and puts the backed-up paths and the dump files back from the newest backup, and starts it again. What you get back is the
recipe's fresh app plus your data paths; a file in those paths that is newer than the backup is overwritten, files outside them are the
recipe's. The database dumps arrive in `/var/backups/hs` inside the instance; loading one into the database is the app's own import (see
its guide). Not tested on hardware yet.

`hs backup ct <name> on` also accepts a **VM**. restic cannot read a running VM disk, so the whole machine is exported to one file each
night. That needs about the used size of the VM as free space in `/var/tmp` (or `HS_VM_EXPORT_DIR`); with too little space the run warns,
skips the VM and counts as failed. The nightly backup waits for the export.

## Check that restoring works
A backup counts only if you can restore from it. These three checks exist; run them yourself and let the server run them for you.

```bash
sudo hs backup drill
sudo hs backup drill ct
sudo hs backup drill ct radarr
```

- `drill` restores 5 random files from the newest backup into a temporary folder and compares them with the originals (run it every
  quarter).
- `drill ct` restores the container that was checked longest ago (smallest first) into a throwaway instance without a network, boots it
  and deletes it. It needs about twice the container's size free in `/var/tmp` (`HS_DRILL_TMP` changes the place). It also checks the
  domain controller backup file and the export file of one VM. It prints the date and age of the snapshot it restored and warns when that
  is older than 3 days (the report then adds "snapshot N days old"). Without a name it picks only containers that are in the backup;
  a container you switched off is not drilled (name it to drill it anyway), and the report shows an info line, not a warning, when
  no container is in the backup.
  A **partial** instance (see above) cannot boot, so its drill restores the paths into a temporary folder and checks that every included
  path and every dump file came back with data; nothing is booted. The report then says "partial: paths and dumps".
  Not tested on hardware yet.
- On the 25th of every month a push message reports the state of the drills; `sudo hs backup report` sends it now (`--dry-run` only
  shows it).

The drills do not cover volumes attached to instances yet.

Once a year, also do the by-hand version: pick three random files, restore them, and compare.

```bash
find /bulk/shares/photos -type f | shuf -n 3
sudo hs backup restore latest <path> --to /bulk/shares/restored
diff <path> /bulk/shares/restored<path>
```

No output means the files are equal. A difference is normal if the file changed since last night's 04:00 run; a missing file or an error
is not: run `hs backup verify` and read the message. Empty the `restored` folder afterwards.

## Snapshots (ZFS layout)
On a ZFS server a share can also be rolled back to a frozen state, which is faster than a restore. `hs share <share> snapshot`,
`snapshots` and `rollback`, and the automatic hourly snapshots, are described in [Storage and disks](storage-and-disks.md). With the
SnapRAID layout there are no snapshots; the backup is the history.

## Rebuild the server
Read the checklist now, not on the day something breaks.

### Checklist for today
- [ ] The backup password is in the password manager, not only on the server (`hs secrets` reminds you).
- [ ] The vault passphrase is there too, and on paper in a second place.
- [ ] You know how to unlock after a boot (`sudo hs unlock`) and have done it.
- [ ] The backup disk is not in the same case as the server, or an off-site copy exists.
- [ ] You can reach the Git repository of the server configuration.
- [ ] You wrote down where the credentials live that are not in the backup: the Cloudflare account, the Tailscale account, the router.
- [ ] `hs backup status` shows a fresh backup, and `hs health` reports no stale restore test.

Not tested on hardware yet: a complete reinstall onto an empty disk with data from the backup, as a whole. The restore of the host files
and the shares is replayed by the repository's test suite.

### Case A: the system disk is gone, the data disks are fine
The installer can do steps 2 to 6 for you: `hs-install` on the stick, "Restore from backup" ([Restore from a backup](install.md#restore-from-a-backup)).
Not tested on hardware yet. The manual steps below stay the reference.

This is the common case. The pools and their data are untouched. The system disk is plain (GPT with an EFI partition and an ext4 root) plus
a small partition for the vault, so a new one is built the same way, and the server then boots to SSH and is unlocked with `hs unlock`.

1. **Have the backup password and the vault passphrase ready.** The new vault may use the same passphrase as before.
2. **Boot the NixOS installer, prepare the new disk.** Set up network and SSH, work as root over SSH. Name the disk only by `by-id`, and
   check with `lsblk -o NAME,SIZE,MODEL,SERIAL,MOUNTPOINTS` that it is not a data disk.

   ```bash
   D=/dev/disk/by-id/<new-system-disk>
   nix-shell -p gptfdisk parted dosfstools git
   sgdisk --zap-all $D
   sgdisk -n1:0:+512M -t1:ef00 -c1:ESP-new -n2:0:-10G -t2:8300 -c2:nixos -n3:0:0 -t3:8309 -c3:vault $D
   partprobe $D; udevadm settle
   mkfs.ext4 -L nixos ${D}-part2
   mkfs.vfat -F32 -n BOOT -i "$(printf %08X $((RANDOM*65536+RANDOM)))" ${D}-part1
   mount ${D}-part2 /mnt
   mkdir -p /mnt/boot && mount -o umask=0077 ${D}-part1 /mnt/boot
   ```

   The third partition stays empty; the vault is made later.
3. **Get the repository.**

   ```bash
   git clone <your-repository> /mnt/etc/nixos
   ```

4. **Restore the host files.** The Hobnix installer stick has no `hs` command (it has `hs-install` and `hs-restore` only). So do this with restic, as follows. A snapshot with the tag `host` must be
   listed. Attach the backup disk read-only if you like: `--no-lock` is then needed, otherwise restic tries to write a lock and waits
   forever.

   ```bash
   mkdir -p /mnt-backup && mount LABEL=backup /mnt-backup
   export RESTIC_REPOSITORY=/mnt-backup/restic
   export RESTIC_PASSWORD='<from the password manager>'
   nix-shell -p restic --run 'restic snapshots --no-lock'
   nix-shell -p restic --run 'restic restore latest --tag host --target /tmp/host --no-lock'
   ```

   On a system that already has `hs` (not the installer), `sudo hs backup config restore --from-disk /dev/disk/by-label/backup --dry-run`
   does the same ([the settings section above](#back-up-and-restore-only-the-settings)); it writes to the running system, not to `/mnt`.
   Not tested on hardware yet.

   The files come back with their old full paths under `/tmp/host`. Copy them into the new root:

   ```bash
   cp -a /tmp/host/etc/nixos/machine.toml /mnt/etc/nixos/machine.toml
   mkdir -p /mnt/var/lib/hs && cp -a /tmp/host/var/lib/hs/. /mnt/var/lib/hs/
   mkdir -p /mnt/etc/ssh && cp -a /tmp/host/etc/ssh/ssh_host_* /mnt/etc/ssh/
   ```

   Copying the SSH host keys keeps your computers from warning about a "new server". `/var/lib/hs` also holds `vault-uuid` (the UUID of the
   **old** vault, not a secret). The links to the secrets point nowhere until a vault exists.
5. **Generate `hardware-configuration.nix` again; do not copy the old one**, it has the UUIDs of the dead disk.

   ```bash
   nixos-generate-config --root /mnt
   ```

   Check that `/` and `/boot` are listed by UUID, and that there is no `boot.initrd.luks` block. If the hardware is different, check the
   network card name (`nic` in `machine.toml`). Old `machine.toml` lines `encryptedRoot`, `unlockIp` and `unlockGateway` have no effect
   and can be deleted.
6. **Install and unmount.**

   ```bash
   nixos-install --no-root-passwd
   ```

   If name resolution fails during the install, write a `nameserver` line to `/mnt/etc/resolv.conf`.

   `--no-root-passwd` leaves `adminuser` without a password and root locked, so `sudo` would not work after the first boot. Set the
   password of `adminuser` before you unmount (it is the one `sudo` asks for; the SSH key still logs you in):

   ```bash
   nixos-enter --root /mnt -c 'passwd adminuser'
   ```

   If you forgot it, boot the installer again, mount the root partition on `/mnt` and run the same command. Then unmount:

   ```bash
   umount /mnt/boot /mnt /mnt-backup
   ```
7. **Set the boot order.** The firmware now knows a new "Linux Boot Manager" entry and still the one of the dead disk. Put the new disk
   first in the firmware menu, or with `efibootmgr` (`nix-shell -p efibootmgr`): `efibootmgr -v` lists the entries, `efibootmgr -n <number>`
   tests one boot (look for `BootNext:`), `efibootmgr -o <n>,<n>` sets the order, `efibootmgr -b <number> -B` removes the old entry.
   Do not choose the legacy entry the menu also shows for the same disk.
8. **First boot.** The server starts as far as SSH on port 22; everything encrypted is locked. Log in and build the system:

   ```bash
   ssh adminuser@homeserver
   sudo hs rebuild
   ```

   Connect the data disks **before** this build. Without them the pool import and the Incus setup fail, `hs rebuild` ends with an error
   and Incus is left without a storage pool. The system from `install.nix` carries `python3` since 2026-11-11; an older install
   fails here with "python: command not found" (a VM rehearsal, fixed in `install.nix`, not tested again).
9. **Make the vault and put back the secrets that are deliberately not in the backup.** The command needs `cryptsetup` (if it is
   missing it stops and changes nothing) and a terminal, or `--yes`. It renames the partition label `vault` to `hs-vault` once the vault
   is about to be made; if the vault cannot be made, the old label is put back, so the path below stays valid for a second try.

   ```bash
   sudo hs vault init /dev/disk/by-partlabel/vault
   printf '%s' '<backup password>' | sudo tee /var/lib/hs/restic-password >/dev/null
   sudo hs vault move
   hs vault status
   ```

   Until `hs vault move` has run, `hs vault list` shows `restic-password  secret  not moved`: the password is a plain file and not yet
   in the vault. Not tested on hardware yet: writing the password through the link into a fresh vault; if the link is missing, `hs vault list` shows
   what exists. Everything else is made again: the router credentials with `hs net setup`, the monitoring password, the off-site access with
   `hs backup offsite set`.
10. **Pools.** ZFS: with the disks connected, the rebuild has usually imported the pools already; look with `zpool list` and import only
    what is missing (`sudo zpool import -f fast bulk` says "no such pool available" for a pool that is already there). SnapRAID: disks are found by their labels and mounted automatically; check with
    `hs pool bulk`. Encrypted: `sudo hs unlock`.
11. **Containers and VMs.** Not tested on hardware yet. If they live in `fast`, the new Incus does not know them; this finds and registers
    them again:

    ```bash
    sudo incus admin recover
    hs ct list
    ```

    In a VM rehearsal the containers came back (`hs ct list`, they start, checksums equal), and so did a virtual machine (it was listed as
    stopped, started, and the file inside had the same checksum; the default profile was empty after the recover, as below, but the VM
    still started because it carries its own root disk). The recover dialog asks for the pool: name
    `default`, driver `zfs`, dataset `fast/incus`. Afterwards the default profile was empty, and
    `hs ct add` said "No root device could be found". `sudo systemctl restart incus-preseed` fixed that. Not tested on hardware yet.

    Check the MAC addresses (`hs mac`) and the router reservations.
12. **Finish.** `hs first-run`, `hs doctor`, `hs health`; open a share from a computer (users sign in again); `sudo tailscale up` if you
    use Tailscale; then `sudo hs backup now`.

After **every** boot the server is locked until someone runs `sudo hs unlock`. Without it the web interface shows LOCKED, Incus waits on
purpose, and `hs update` and `hs rebuild` end with an error. `hs unlock --status` shows what is still closed. Set `keyMap` in
`machine.toml` if you type the passphrase at the console.

### Case B: a data pool or disks are lost
1. Install the new disks (and, if the system is new too, do Case A up to step 10).
2. **Create the pool again.** The dialog asks for the filesystem and encryption; do not forget the parity disk with SnapRAID.
   A ZFS pool needs at least two disks ("Pick at least two disks." with one).

   ```bash
   sudo hs pool bulk add
   ```

3. **Bring the shares back to their old place** (the backup knows the full paths), publish them and set permissions.
   `/var/lib/hs/restic-password` must exist first (after a new system disk, Case A step 9 puts it back). Without it `hs backup restore`
   says "Not set up yet. Run: hs backup init <device>"; do **not** run that, it erases the backup disk. The backup disk must be
   writable: restic writes a lock, and on a disk attached read-only the restore waits for minutes.

   ```bash
   sudo hs backup restore latest /bulk/shares --to /
   sudo hs backup restore latest /bulk/sensitive --to /
   sudo hs share repair
   ```

   A restore with `--to /` overwrites the files at that path on this server, so it shows a plan and asks you to type the path first
   (for example `/bulk/shares`); it then offers to run as a background job. Other targets ask nothing.

   A restore with `--to /` keeps the owners of the snapshot (restic restores them as root), so the container-owned folders in
   `/bulk/sensitive` stay container-owned (for example 1000000:1000000); `hs share repair` does not hand `sensitive` over. A first run of
   this step in a VM re-owned everything to `adminuser:users` and broke those folders (issue #532); that is fixed. Check with
   `ls -ld /bulk/sensitive/*`. `hs share repair` does hand the folders under `/bulk/shares` over to `adminuser:users` (the share root
   gets mode 2775, files of another owner or group, such as 1000:1000, become `adminuser:users`); that is intended, because everything
   in a share is written as `adminuser`. It needs the full system with Samba; on the minimal system it says so and stops.
   Steps 1 to 3 ran in a VM with ZFS and a test backup; not on hardware yet.

   On the ZFS layout every share is its own dataset. The restore of `/bulk/shares`, `/bulk/sensitive` or one share folder below them
   therefore creates the datasets that are missing (`bulk/shares/<name>`, `bulk/sensitive/<name>`) before it writes the files, so
   they come back as shares and not as plain folders. It prints the list first, skips names that already are datasets, leaves a
   plain folder that already holds files alone, and stops before restoring if a dataset cannot be created. The datasets are new:
   `sudo hs share repair` publishes them, and like every new share they are open to Domain Admins only until you set permissions.
   On SnapRAID the folders are the shares and nothing is created. Not tested on hardware yet.

   Then `sudo hs share <share> perm` for permissions, and `sudo hs pool bulk sync`. Only one share or file: `hs share <share> restore
   [<path>]` puts it into the share `restored`.

   **SnapRAID: the first sync after new disks.** The disks are formatted again, so their UUIDs differ from the ones SnapRAID remembers,
   and `sudo hs pool bulk sync` stops with "Too many disks have changed UUIDs since the last 'sync'". Nothing is wrong with the
   restored data. SnapRAID has this check to catch a disk mounted in the wrong place, so `hs` never overrides it by itself. Check
   with `hs pool bulk` that every data disk and the parity disk are the ones you just added, then run once:

   ```bash
   sudo hs pool bulk sync --force-uuid
   ```

   Do not use it when you did not change any disk: then a disk may be mounted in the wrong place. Not tested on hardware yet (a VM
   rehearsal found the message).
4. **Containers.** Not tested on hardware yet. Create a container of the same kind (`hs ct add <name>`), restore the files from the snapshot
   `ct:<name>` and copy them in:

   ```bash
   mkdir -p /var/tmp/restore
   sudo hs backup restore latest <path-in-container> --tag ct:<name> --to /var/tmp/restore
   incus file push -r /var/tmp/restore/<path> <name>/<parent-folder>/
   ```

   The folder `--to` must exist. The snapshot holds the path **on the host**, not inside the container (for a ZFS container
   `/var/lib/incus/storage-pools/default/containers/<name>/rootfs/<path-in-container>`): look it up with `hs backup find <name>` and give that
   full path. `incus file push -r` puts the folder you name **into** the target, so give the parent folder as the target, not the folder
   itself. The default restore re-owns the files to `adminuser:users` (1000:100 in the VM); check the owners inside the container, and add
   `--keep-owner` to keep the owners of the snapshot. In a VM rehearsal 12 of 12 files
   came back with equal checksums. Not tested on hardware yet.

   Docker applications: restore the project folders and load the databases from the dumps in `/var/lib/hs/backup-dump/<container>`.
   `hs backup drill ct` proves each month that a container boots from its snapshot; restoring into a new container is not covered by it.
5. **Domain controller.** Ran in a VM with a test domain (a user and a group came back, `samba-ad-dc` answered); not tested on
   hardware, with a real router or with a Windows client yet.

   1. Get the backup file out of the host snapshot. `--tag host` and `--to` are required; the full original path is recreated below
      the folder:

      ```bash
      sudo hs backup restore latest /var/lib/hs/backup-dc --tag host --to /var/tmp/dc-restore
      sudo hs backup restore latest /var/lib/samba/private --tag host --to /var/tmp/dc-restore
      ```

      The file is `/var/tmp/dc-restore/var/lib/hs/backup-dc/domain-backup.tar.bz2`. It holds the keys of your domain: keep it private
      and delete the folder when you are done.
   2. Install the recipe if the system does not have it yet (`sudo hs pkg fetch`, then `sudo hs pkg install domain`), and make a new `dc1`
      VM with it: `sudo hs recipe domain`. This builds a new, empty domain and joins this server to it. The first run of the recipe can
      stop with a failed rebuild (`samba-winbindd`) or a failed join; start it again, it continues.
   3. Put the host's own domain secrets back. The join in 2 replaced them with those of the empty domain, and the server is no longer
      a member of the real one until you do:

      ```bash
      sudo install -m 600 -o root -g root /var/tmp/dc-restore/var/lib/samba/private/secrets.tdb /var/lib/samba/private/secrets.tdb
      ```

   4. Copy the backup file into `dc1` and restore it there. The target folder must not exist yet, so the new, empty domain of 2 is
      moved aside first. The name must be a new one: the old name (`DC1`) is still in the domain data and Samba refuses it ("already
      exists"). The restored controller then answers as `dc1new.<domain>` and `dc1.<domain>` does not resolve any more:

      ```bash
      incus file push /var/tmp/dc-restore/var/lib/hs/backup-dc/domain-backup.tar.bz2 dc1/root/
      incus exec dc1 -- systemctl stop samba-ad-dc
      incus exec dc1 -- mv /var/lib/samba /var/lib/samba.fresh
      incus exec dc1 -- samba-tool domain backup restore --backup-file=/root/domain-backup.tar.bz2 --targetdir=/var/lib/samba --newservername=DC1NEW
      incus exec dc1 -- sh -c 'cp /var/lib/samba/etc/smb.conf /etc/samba/smb.conf; cp /var/lib/samba/private/krb5.conf /etc/krb5.conf'
      incus exec dc1 -- systemctl restart samba-ad-dc
      ```

      Samba says "check the smb.conf settings": that is what the `cp` line is for; it worked in the rehearsal.
   5. Check: `incus exec dc1 -- samba-tool user list` shows your users, `wbinfo -u` on the server lists them, and
      `sudo hs backup now` makes a backup of the restored controller. Because the name changed, point the router's DNS entry at the
      new address and check the name your clients use.

   The rehearsal did not cover a client domain join, a reboot or the real router.

### Case C: the server and the backup disk are both gone
Only the off-site copy is left. You need its address and its OWN password (written down when it was created; the backup disk's password does
not open it, unless the repository is an old one). Do Case A with a new vault, but read the host files from the off-site repository:

```bash
export RESTIC_REPOSITORY='<address from the password manager, e.g. sftp:user@host:restic>'
export RESTIC_PASSWORD='<the off-site password>'
export AWS_ACCESS_KEY_ID='<only for S3>' AWS_SECRET_ACCESS_KEY='<only for S3>'
restic snapshots
```

The address, the S3 keys and the off-site password are deliberately NOT in any backup (a copy of the key inside the repository it protects would
be worthless). On a rebuilt server, set the off-site target again with `hs backup offsite set ...` (type the saved password into
`/var/lib/hs/restic-offsite-password`, root-only), then `hs backup restore latest <path> --repo offsite` and
`hs backup find <name> --repo offsite` work.
Afterwards set up a new backup disk with `hs backup init` and the off-site copy again with `hs backup offsite set ...`.
Not tested on hardware yet.

### After a rebuild
- [ ] `hs doctor` is green and `hs health` reports nothing.
- [ ] `sudo hs backup now`, then `sudo hs backup drill`: the new server backs up and can restore.
- [ ] A share opens from a computer and the permissions are right.
- [ ] Containers run, fixed addresses exist in the router (`hs net ip <ct>`), and any tunnel is connected.
- [ ] `hs secrets` shows the right permissions, and the backup password still has a second copy.

### Practise
Once a year, rehearse in a throwaway VM: a virtual machine with the NixOS installer, two small virtual data disks and a virtual `backup`
disk (a copy of the repository, or a fresh `hs backup init` with test data; the installer has no `hs` and no `restic` on `PATH`:
use `nix-shell -p restic`, and attach the disk read-only with `--no-lock` on every restic command). Do Case A (disk with a vault partition, clone the
repository, host files with restic, a new `hardware-configuration.nix`, `nixos-install`, boot order, `hs vault init`, the password by
hand, `sudo hs unlock`, `hs rebuild`, pools). Then Case B: empty the data disks, add the pool, restore the shares and compare
checksums. This is the part nobody has run on real hardware yet.

A rehearsal in two VMs (Case A, 2026-11-11) went through to a booting system with the old SSH key and host keys. Open: on a read-only
backup disk `hs backup status` reported the repository as missing (the cause is not known; use a writable mount for it), and the
`hs` command did not exist on a fresh install until the first `nixos-rebuild switch` (changed: it is part of `install.nix` now, seen in a VM
on 2026-11-11). Case B and the containers (steps 8, 10, 11) also ran in VMs that day; the findings are in the steps above.

The repository has a partial rehearsal, `tests/rebuild-vm.sh` (`scripts/dev/t vm`): a clean VM gets only the backup volume and the passphrase and
must bring back the host files and the shares with the same checksums. It does not cover the reinstall, boot, vault or pools. Not tested on hardware yet: it has not been run. Write down what did not match this guide and report it.

## Check that it worked
- `hs backup status` shows a snapshot from last night and enough free space on the backup disk.
- `sudo hs backup drill` reports equal files.
- `hs health` has no backup problem and no stale restore test.
- Both passwords are in the password manager and on paper in a second place.

## If something goes wrong
| Symptom | Cause | Fix |
| --- | --- | --- |
| `hs backup now` says the vault is closed | the server is locked | `sudo hs unlock` |
| a run ends "no space left" | the backup disk is full | `sudo hs backup prune`, then add disk space or switch shares off |
| a share is missing from the backup | new shares start out | `sudo hs backup <share> on` |
| the container is not in the backup | it was not running, or not switched on | `sudo hs backup ct <name> on` while it runs |
| restic cannot open the repository | wrong password or the wrong disk | check the password in the password manager and the disk label |
| the first restore after a rebuild shows no `host` snapshot | the wrong repository or an empty backup | `restic snapshots` and check `RESTIC_REPOSITORY` |
| the `hs` command does not exist on the new system | the system was installed with an older `install.nix` | `sudo nixos-rebuild switch`, then `hs` is there |
| everything is locked after the rebuild | normal | `sudo hs unlock` |

## Next
- [Encryption and vault](encryption-and-vault.md): the passphrase and the vault you remake in Case A.
- [Operations](operations.md): health messages and alerts that tell you about a failed backup.
- [Storage and disks](storage-and-disks.md): replace a failed data disk without a rebuild.

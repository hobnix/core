# shellcheck shell=bash
# The name of the backup disk, typed to confirm a destructive change to it (hs backup prune, ADR 0036). One word for the terminal
# (backup.sh) and for the web interface (backup-change.sh plan prune): they must ask for the same name.
# Reads: HS_BACKUP_DEV (test knob; default /dev/disk/by-label/backup)

backup_disk_name() {   # the kernel name of the disk behind the label link (sdc), as `hs backup init` asks for it
  basename "$(readlink -f "${HS_BACKUP_DEV:-/dev/disk/by-label/backup}")"
}

#!/usr/bin/env bash
# help: take a share away without destroying its files: detach it from the instances, rename the folder to <share>.deleted-<date>, remove the Samba share
# help.de: eine Freigabe wegnehmen, ohne ihre Dateien zu zerstören: aus den Instanzen lösen, den Ordner in <Freigabe>.deleted-<Datum> umbenennen, die Samba-Freigabe entfernen
# args: <share> [--dry-run]
# System-layer command behind `hs sys shares start <share> delete` (share-change.sh). Nothing is erased: the folder stays on its disks
# (a dataset on ZFS) under the new name, which `hs share repair` never publishes again. Order: (1) the rename is checked with its own
# dry run (refused while the upload cache is on, a taken name ...), so a refusal changes nothing; (2) the instances that mount the share
# or a folder in it lose that device; (3) manage-shares.sh --rename (the folder on every disk, under the bulk lock); (4) the Samba share
# of the new name is removed. --dry-run prints these steps as indented commands and takes no lock. If the folder is already gone (deleted by hand), only the instance mounts and the Samba share are removed. Locks (ADR 0038 JR41): the storage lock first (a share on a data pool, as manage-shares.sh decides), then those instances, read again under the lock, all before the first device is removed; a busy one refuses and nothing is detached. Test knobs: HS_MANAGE_SHARES, HS_INCUS, HS_NET, HS_DELETE_STAMP, HS_BULK, HS_LOCK, HS_ILOCK_DIR, HS_LOCKED_FLAG.
set -euo pipefail
here=$(dirname "$0")
. "$here/lib/instance.sh"
. "$here/lib/live.sh"
. "$here/lib/bulklock.sh"
# shellcheck source=scripts/lib/ilock.sh
. "$here/lib/ilock.sh"
. "$here/lib/sharepath.sh"
live_refresh_shares() { live_refresh event:share.changed; }
manage=${HS_MANAGE_SHARES:-$here/manage-shares.sh}
incus=${HS_INCUS:-incus}
net=${HS_NET:-net}

share=${1:-}; dry=false
[ "${2:-}" != --dry-run ] || dry=true
[[ "$share" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || { echo "usage: share-delete.sh <share> [--dry-run]" >&2; exit 1; }
stamp=${HS_DELETE_STAMP:-$(date +%Y%m%d)}
new="$share.deleted-$stamp"

BULK=${HS_BULK:-/bulk}
FAST=${HS_FAST:-/fast}
path=$("$net" conf getparm "$share" path 2>/dev/null || true)
case "$path" in
  "$BULK"/shares/*|"$BULK"/sensitive/*|"$FAST"/shares/*|"$FAST"/sensitive/*) ;;
  *) echo "'$share' is not a folder under /bulk or /fast (shares, sensitive): it can't be deleted here." >&2; exit 1 ;;
esac

# The folder is gone (deleted by hand, e.g. in a file manager): nothing to rename, only the dead Samba share to drop. Only when the pool is
# plainly mounted and unlocked: a missing folder is otherwise "not mounted", not "gone".
gone=false
if [ ! -e "$path" ] && [ ! -e "${HS_LOCKED_FLAG:-/run/hs/storage-locked}" ] && [ -d "$(dirname "$path")" ]; then
  # the root of this very share (shares or sensitive) must exist and be mounted: otherwise the folder is "not mounted", not "gone"
  if [ -n "${HS_BULK:-}${HS_FAST:-}" ] || [ "$(findmnt -n -T "$(dirname "$path")" -o TARGET 2>/dev/null || true)" != / ]; then gone=true; fi
fi

# (1) the rename decides first: nothing has changed when it refuses
if ! $gone; then
  rc=0; out=$(bash "$manage" "$share" --rename "$new" --dry-run </dev/null 2>&1) || rc=$?
  if [ "$rc" -ne 0 ]; then printf '%s\n' "${out:-the rename of '$share' was refused without a message}" >&2; exit 1; fi
fi

# (2) the devices of instances that mount the share or a folder inside it: instance<TAB>device
read_mounts() {
  mapfile -t mounts < <("$incus" list -f json 2>/dev/null | jq -r --arg p "$path" '.[] | .name as $n | .devices // {} | to_entries[]
    | select(.value.type == "disk" and ((.value.source // "") == $p or ((.value.source // "") | startswith($p + "/"))))
    | [ $n, .key ] | @tsv' || true)
  for m in "${mounts[@]}"; do [ -n "$m" ] || continue; refuse_if_locked "${m%%$'\t'*}" "$(t 'removing a device')"; done
}
# the instances of `mounts` are held to the end of the run (a parent that holds them already makes this a no-op)
hold_mounts() {
  local m
  mount_names=()
  for m in "${mounts[@]}"; do if [ -n "$m" ]; then mount_names+=("${m%%$'\t'*}"); fi; done
  # --try: a busy instance is the plain refusal (instance.busy) also for a mount that appeared under the lock, not the order refusal
  if [ ${#mount_names[@]} -gt 0 ]; then ilock_hold --try "${mount_names[@]}" || refuse_code instance.busy "$ilock_why"; fi
}
read_mounts

if $dry; then
  for m in "${mounts[@]}"; do
    [ -n "$m" ] || continue
    printf '  incus config device remove %s %s\n' "${m%%$'\t'*}" "${m#*$'\t'}"
  done
  if $gone; then printf '  net conf delshare %s\n' "$share"; exit 0; fi
  printf '  hs share %s rename %s\n' "$share" "$new"
  printf '  net conf delshare %s\n' "$new"
  exit 0
fi

# The locks, all before the first change (ADR 0038 JR10, JR41): the storage lock first, then the instances of the mounts. A busy one
# refuses here, with nothing detached.
if [ "$(share_pool_role "$(share_tier_of_path "$path" 2>/dev/null || true)" 2>/dev/null || true)" = data ]; then
  bulk_lock_wait 600 || { echo "Parity sync, cache mover or a rename is running, try again later." >&2; exit 1; }
  if $gone && [ -e "$path" ]; then echo "The folder of '$share' is back; run the delete again." >&2; exit 1; fi
fi
hold_mounts
read_mounts   # read again under the lock: a mount that appeared meanwhile is a late take (refused when busy, nothing changed yet)
hold_mounts

removed=()
for m in "${mounts[@]}"; do
  [ -n "$m" ] || continue
  ct=${m%%$'\t'*}; dev=${m#*$'\t'}
  ict config device remove "$ct" "$dev"
  removed+=("$ct:$dev")
  echo "detached $dev from $ct"
done
if $gone; then
  "$net" conf delshare "$share"
  echo "'$share' is removed from Samba. Its folder was already gone."
  live_refresh_shares
  exit 0
fi
if ! bash "$manage" "$share" --rename "$new"; then
  echo "The rename failed. The share is still published under its old name." >&2
  [ ${#removed[@]} -eq 0 ] || echo "These mounts were already detached: ${removed[*]} (add them again with: hs ct <instance> storage add)" >&2
  exit 1
fi
"$net" conf delshare "$new"
echo "'$share' is deleted. Its files are in $(dirname "$path")/$new until you remove that folder by hand."
live_refresh_shares

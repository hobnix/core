#!/usr/bin/env bash
# help: create a folder under /bulk/shares (read/write) or /bulk/sensitive (read-only), or with --fast on the SSD pool under /fast, published as its own Samba share
# help.de: legt einen Ordner unter /bulk/shares (lesen/schreiben) oder /bulk/sensitive (nur lesen), mit --fast auf dem SSD-Pool unter /fast, an, als eigene Samba-Freigabe veröffentlicht
# args: <name> [--sensitive] [--fast] [--pool <pool>] [--ct <container> <path>] [--as <uid>:<gid>]
set -euo pipefail
. "$(dirname "$0")/lib/ui.sh"
. "$(dirname "$0")/lib/instance.sh"
. "$(dirname "$0")/lib/live.sh"
. "$(dirname "$0")/lib/sharepath.sh"
. "$(dirname "$0")/lib/pools.sh"
. "$(dirname "$0")/lib/created.sh"
# shellcheck source=scripts/lib/ilock.sh
. "$(dirname "$0")/lib/ilock.sh"
refuse_terminal() { [ -n "${HS_CALLER:-}" ] || fail "$1"; }   # refuse_code: on the terminal a failure, else the lines for the interface
live_refresh_shares() { live_refresh event:share.changed; }

usage() {
  say "usage: hs share add <name> [--sensitive] [--fast] [--pool <pool>] [--ct <container> <path>]"
  say "  --sensitive  put it under /bulk/sensitive (Samba: read-only)"
  say "  --fast       put it on the SSD pool (/fast/shares or /fast/sensitive) instead of the disks"
  say "  --pool       put it on that pool (a data or apps pool; default: the first data pool)"
  say "  --ct         also mount it into a container at <path>"
  say "  --as         with --ct: the user and group inside the container that should be able"
  say "               to write (numbers; hs ct list shows them). Default: user 1000, group 100"
  exit 1
}

# a container can have one 1:1 mapped user only: say which one is in the way
idmap_conflict() {   # idmap_conflict <current raw.idmap>
  warn "$(t "'%s' already maps a different user to the share owner:" "$ct")"
  local l
  while IFS= read -r l; do note "$l"; done <<<"$1"
  note "Only one user per container can write to shares. Use that one, or remove the mapping:"
  note "  incus config unset $ct raw.idmap"
  exit 1
}

[ $# -ge 1 ] || usage
name="$1"; shift
parent="shares"
ct=""; ctpath=""
pool_arg=""
as_uid=""; as_gid=""

while [ $# -gt 0 ]; do
  case "$1" in
    --sensitive) parent="sensitive"; shift ;;
    --fast)      pool_arg="@fast"; shift ;;
    --pool)      [ $# -ge 2 ] || usage; pool_arg="$2"; shift 2 ;;
    --ct)        [ $# -ge 3 ] || usage; ct="$2"; ctpath="$3"; shift 3 ;;
    --as)        [ $# -ge 2 ] || usage
                 [[ "$2" =~ ^[0-9]+:[0-9]+$ ]] || usage
                 as_uid="${2%%:*}"; as_gid="${2##*:}"; shift 2 ;;
    *) usage ;;
  esac
done

[[ "$name" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || fail "$(t "invalid name '%s'" "$name")"

# no pool of the needed role: say so before anything changes (a server without a `pools` line has the legacy rows and never gets here)
if ! pool_default data >/dev/null; then
  fail "Shares need a pool, and this server has none. Add one: hs pool <name> add (free disks: hs storage discover)."
elif [ "$pool_arg" = "@fast" ] && ! pool_default apps >/dev/null; then
  fail "$(t 'There is no SSD pool (role apps). Leave out --fast to put the share on %s.' "$(pool_default data)")"
fi

# the pool: the first data pool by default, --fast the first apps pool, --pool a named one (legacy server: bulk and fast)
case "$pool_arg" in
  "")    tier=$(pool_default data) ;;
  @fast) tier=$(pool_default apps) ;;
  *)
    if ! pool_exists "$pool_arg"; then
      fail "$(t "There is no pool called '%s'. Pools for shares: %s." "$pool_arg" "$(pool_names | paste -sd, - | sed 's/,/, /g')")"
    fi
    tier="$pool_arg" ;;
esac
# "zfs": one dataset per share. "snapraid": a plain folder on the merged disks. A share on an apps pool is always a ZFS dataset.
bulk_type=$(share_pool_kind "$tier")
dir="$(share_root "$tier")/$parent/$name"
# a new share needs a free name; with --ct an existing share is mounted (manage-ct --add-storage, hs docker mount, recipes): that stays idempotent
if [ -z "$ct" ] && share_name_taken "$name"; then fail "$(t "A share called '%s' exists already." "$name")"; fi

# Check everything that can refuse the mount before creating anything, so a
# refused request leaves no empty share behind.
if [ -n "$ct" ]; then
  # With --ct the instance is changed: it is locked to the end of the run, before the first question to Incus and so before anything is
  # made (ADR 0038 JR38). Without --ct no instance is changed and nothing is locked.
  if ilock_valid_name "$ct"; then ilock_hold "$ct"; fi
  incus info "$ct" >/dev/null 2>&1 || fail "$(t "'%s' does not exist." "$ct")"
  ilock_check_name "$ct"   # a word that Incus answers but that cannot be locked
  refuse_if_locked "$ct" "$(t 'adding a device')"
  if incus config device get "$ct" "$name" type >/dev/null 2>&1; then
    fail "$(t "'%s' already has a device called '%s'." "$ct" "$name")"
  fi
  # shares are written through a 1:1 user mapping (see map_user below); a
  # container can have only one such user
  if [ "$parent" = shares ] && { [ -n "$as_uid" ] || [ "$bulk_type" = snapraid ]; }; then
    want=$(printf 'uid 1000 %s\ngid 100 %s' "${as_uid:-1000}" "${as_gid:-100}")
    have=$(incus config get "$ct" raw.idmap)
    if [ -n "$have" ] && [ "$have" != "$want" ]; then
      idmap_conflict "$have"
    fi
  fi
fi

share_was_there=false; [ ! -e "$dir" ] || share_was_there=true   # the ledger lists a share only when this run made it
if [ "$(pool_role "$tier")" = apps ]; then
  zfs list -H -o name "$tier/$parent" >/dev/null 2>&1 || zfs create -o "mountpoint=/$tier/$parent" "$tier/$parent"
  zfs list -H -o name "$tier/$parent/$name" >/dev/null 2>&1 || zfs create "$tier/$parent/$name"
elif [ "$bulk_type" = snapraid ]; then
  if [ "$(pools_source)" = legacy ]; then mroot=/$tier; else mroot=$(pool_root "$tier"); fi
  mountpoint -q "$mroot" || fail "$mroot is not mounted. Add disks first: hs pool $tier add"
  if ! mk_err=$(mkdir -p "$dir" 2>&1); then
    # mergerfs refuses to create anything when every data disk has less free space than minfreespace (10 GiB): small test disks
    case "$mk_err" in
      *"No space left"*) fail "$(t "Cannot create the share folder: no data disk has more free space than the reserve (minfreespace, 10 GiB), so the pool refuses new folders. Free space or add a bigger disk: hs pool $tier add")" ;;
    esac
    fail "$mk_err"
  fi
else
  # -p also creates <pool>/sensitive the first time it's needed
  zfs create -p "$tier/$parent/$name"
fi

# Samba acts as adminuser on /bulk/shares; setgid keeps the group on new files.
# Sensitive folders stay root-owned, the container sets its own permissions.
if [ "$parent" = shares ]; then
  chown adminuser:users "$dir"
  chmod 2775 "$dir"
fi

# The host id a user of the container has: where its files end up owned on disk.
host_id() {   # host_id <uid|gid> <number>
  incus config get "$ct" volatile.idmap.current | jq -r --argjson n "$2" --arg kind "$1" '
    [ .[] | select((if $kind == "uid" then .Isuid else .Isgid end) and .Nsid <= $n and $n < .Nsid + .Maprange) ][0]
    | if . == null then empty else .Hostid + ($n - .Nsid) end'
}

# Make one user of the container the same as the share owner on the server
# (adminuser:users), so what the app writes stays editable from Windows.
# Works on every filesystem, unlike id-shifted mounts.
map_user() {   # map_user <uid> <gid>
  local want
  want=$(printf 'uid 1000 %s\ngid 100 %s' "$1" "$2")
  local have
  have=$(incus config get "$ct" raw.idmap)
  if [ "$have" = "$want" ]; then return; fi
  if [ -n "$have" ]; then
    idmap_conflict "$have"
  fi
  printf '%s\n' "$want" | ict config set "$ct" raw.idmap -
  after=$(t "Restart the container (incus restart %s). Inside it, user %s / group %s can write to %s." "$ct" "$1" "$2" "$ctpath")
}

after=""
if [ -n "$ct" ]; then
  if [ "$parent" = shares ]; then
    if [ -n "$as_uid" ]; then
      map_user "$as_uid" "$as_gid"
      ict config device add "$ct" "$name" disk source="$dir" path="$ctpath"
    elif [ "$bulk_type" = snapraid ]; then
      # The merged filesystem can't shift ids: default to user 1000 / group 100
      map_user 1000 100
      ict config device add "$ct" "$name" disk source="$dir" path="$ctpath"
    else
      # ZFS supports id-shifted mounts: root in the container is root on disk
      ict config device add "$ct" "$name" disk source="$dir" path="$ctpath" shift=true
    fi
  else
    # Container-managed data: hand the folder to the user that writes it
    uid=${as_uid:-0}; gid=${as_gid:-0}
    if [ "$bulk_type" = snapraid ]; then
      huid=$(host_id uid "$uid"); hgid=$(host_id gid "$gid")
      [ -n "$huid" ] && [ -n "$hgid" ] || fail "$(t "Can't read the id mapping of '%s' (start it once first)." "$ct")"
      chown "$huid:$hgid" "$dir"
      ict config device add "$ct" "$name" disk source="$dir" path="$ctpath"
    else
      chown "$uid:$gid" "$dir"
      ict config device add "$ct" "$name" disk source="$dir" path="$ctpath" shift=true
    fi
  fi
fi

$share_was_there || created share "$name" "$dir"
ok "$(t "%s created" "$dir")${ct:+$(t ", mounted in %s at %s" "$ct" "$ctpath")}"
[ -z "$after" ] || note "$after"

# Publish it as its own Samba share, so access can be set per user
bash "$(dirname "$0")/sync-shares.sh"
live_refresh_shares

#!/usr/bin/env bash
# help: create and edit containers/VMs and their storage (fast volumes, bulk shares) in a full-screen interface
# help.de: Container/VMs und ihren Speicher (fast-Volumes, bulk-Freigaben) anlegen und ändern, in einer Vollbild-Oberfläche
# args: [--plain]
set -euo pipefail

# Everything the interface (the web interface, Instances) does goes through this script:
#   --list                                   instances, tab separated (name, type, state, address, ram, cpu, autostart, mac pinned, docker, disk,
#                                            snapshots, last snapshot, memory in use, cpu time, bindings, last start (UTC), owner (user.hs.managed_by, - when none))
#   <name> --storage                         disk devices of an instance, tab separated
#   --create <name> [--vm] [--docker] [--ram MB] [--cpu N] [--disk GB] [--ip <address>] [--profile <vlan>] [--pool <incus pool>] [--iso <file>]
#                                            --pool puts the disk on that Incus storage pool (hs sys ct pools), --iso (a VM only) makes an empty VM that
#                                            boots from that installer image (the ISO library, hs iso) instead of the Debian image
#   --profiles                               network profiles to create on: name, network or bridge, description
#   <name> --users                           users that run services inside: name, uid, gid, commands
#   <name> --add-storage <fast|shares|sensitive> <storage-name> <path> [-s <apps pool>] [--readonly] [--as <uid>:<gid>]
#                                            kind fast = a volume on an apps pool (-s names it; default: the first apps pool; shares/sensitive: a share on its own pool)
#   <name> --snapshots                       snapshots: name, date
#   <name> --snapshot [label] | --restore <snapshot> | --delete-snapshot <snapshot>
#   <name> --update                          snapshot, then update the software inside
#   <name> --remove-storage <device>
#   <name> --set key=value ...               ram, cpu, disk (number or "none"), autostart (on|yes|off|no: on sets boot.autostart=true, off UNSETS the
#                                            key so Incus restores the last state; the list shows true or false), docker (yes/no),
#                                            ip (fixed address, reserved in UniFi: hs net setup)
#   <name> --start | --stop [--keep-off] | --restart | --delete     --keep-off: also unset boot.autostart so it stays off after a reboot
# Add --dry-run to any change to print the commands instead of running them; --yes skips the typed name of --delete (jobs).
# A change holds the lock of its instance to the end of the run (lib/ilock.sh, ADR 0038 JR24); a list, a read and a dry run take none.

here=$(dirname "$0")
. "$here/lib/ui.sh"
. "$here/lib/instance.sh"
. "$here/lib/sharepath.sh"
. "$here/lib/ilock.sh"
refuse_terminal() { [ -n "${HS_CALLER:-}" ] || fail "$1"; }   # refuse_code: on the terminal a failure, else the lines for the interface
usage() {
  say "usage: hs ct list [--plain]"
  say "       (the options used by the interface are listed at the top of scripts/manage-ct.sh)"
  exit 1
}

dry=false
plain=false
yes=false
words=false   # --hs-words: set by the `hs ct <name> ...` rows of registry.tsv; what a person typed is honoured or refused, never ignored
args=()
for a in "$@"; do
  case "$a" in
    --dry-run) dry=true ;;
    --plain)   plain=true ;;
    --yes)     yes=true ;;   # a background job asks nothing (the interface checked the typed name)
    --hs-words) words=true ;;
    *)         args+=("$a") ;;
  esac
done
set -- "${args[@]}"

# run a command, or only print it with --dry-run
run() {
  if $dry; then
    # the plan names the command itself, not the helper (ct-change.sh reads these lines)
    if [ "$1" = ict ]; then printf '  incus'; else printf '  %s' "$1"; fi
    printf ' %q' "${@:2}"; echo
  else
    "$@"
  fi
}

refuse_word() { fail "$(t "Unknown option or word: '%s'. Nothing was changed." "$1")"; }

# Checks what came through the `hs ct <name>` words, before anything happens. --yes is refused: remove must not lose its typed name.
check_words() {   # check_words <ct> <action> [<typed>...]
  local name=$1 action=$2 a
  shift 2
  if $yes && [ "$action" = --delete ]; then
    fail "$(t "'hs ct %s remove' does not take --yes: you confirm by typing the name. Nothing was changed." "$name")"
  fi
  ! $yes || refuse_word --yes
  ! $plain || refuse_word --plain
  case "$action" in
    --start|--restart|--delete) [ $# -eq 0 ] || refuse_word "$1" ;;
    --stop) [ "${1:-}" != --keep-off ] || shift
            [ $# -eq 0 ] || refuse_word "$1" ;;
    --update) for a in "$@"; do [ "$a" = --foreground ] || refuse_word "$a"; done ;;
    --autostart) [ $# -ge 1 ] || usage; [ $# -eq 1 ] || refuse_word "$2" ;;
    --restore|--remove-storage)
      [ $# -ge 1 ] || usage
      [[ "$1" != -* ]] || refuse_word "$1"
      [ $# -eq 1 ] || refuse_word "$2" ;;
    --set) for a in "$@"; do case "$a" in ram=*|cpu=*|disk=*|ip=*|autostart=*|docker=*) ;; *) refuse_word "$a" ;; esac; done ;;
  esac
}

# Reserve a fixed address for an instance in UniFi and restart it so it takes it.
# In a dry run the instance may not exist yet; the checks (address free, outside
# the DHCP range) still run, against a placeholder MAC.
fix_ip() {   # fix_ip <instance> <ip>
  local mac=""
  mac=$(incus query "/1.0/instances/$1" 2>/dev/null | jq -r '.expanded_devices.eth0.hwaddr // empty' || true)
  if $dry; then
    bash "$here/unifi.sh" set-ip "${mac:-00:00:00:00:00:00}" "$2" "$1" --dry-run
    echo "  incus restart $1"
    return
  fi
  [ -n "$mac" ] || fail_fix "$(t "'%s' has no pinned MAC yet, can't reserve an address." "$1")" "hs mac $1"
  bash "$here/unifi.sh" set-ip "$mac" "$2" "$1"
  ict restart "$1"
}

valid_name() { [[ "$1" =~ ^[a-z][a-z0-9-]*$ ]] || fail "$(t "invalid name '%s' (lowercase letters, digits, -)" "$1")"; }
number()     { [[ "$2" =~ ^[0-9]+$ ]] || fail "$(t "%s must be a number, got '%s'" "$1" "$2")"; }

list() {
  incus list -f json | jq -r '.[] | [
    .name,
    (if .type == "virtual-machine" then "vm" else "ct" end),
    .status,
    ((.state.network // {}) | (.eth0 // .enp5s0 // {}) | (.addresses // [])
       | map(select(.family == "inet")) | .[0].address // "-"),
    (.config["limits.memory"] // "-"),
    (.config["limits.cpu"] // "-"),
    (if .config["boot.autostart"] == "true" then "true" else "false" end),
    ((.expanded_devices.eth0.hwaddr // "") | if . == "" then "no" else "yes" end),
    (.config["security.nesting"] // "false"),
    (.expanded_devices.root.size // "-"),
    ((.snapshots // []) | length),
    ((.snapshots // []) | last | .created_at // "-" | .[0:10]),
    (.state.memory.usage // 0),
    (.state.cpu.usage // 0),
    ([.expanded_devices | to_entries[] | select(.value.type == "disk" and (.value.path // "") != "/")] | length),
    ((.last_used_at // "") | if . == "" or startswith("0001") then "-" else .[0:19] | sub("T"; " ") end),
    ((.config["user.hs.managed_by"] // "") | if . == "" then "-" else . end)
  ] | @tsv'
}

# Users with running processes inside, without root and the system's own daemons:
# these are the candidates for "which user of the app should be able to write".
users() {
  incus exec "$1" -- ps -eo user:32,uid,gid,comm --no-headers 2>/dev/null |
    awk '$2 != 0 && $1 !~ /^(systemd-|messagebus|polkitd|_apt|nobody|syslog|sshd|Debian-exim|postfix|chrony|_chrony|ntp)/ {
           key = $1 "\t" $2 "\t" $3
           if (!(key in seen)) { seen[key] = $4; order[++n] = key }
           else if (index(seen[key], $4) == 0) seen[key] = seen[key] ", " $4
         }
         END { for (i = 1; i <= n; i++) print order[i] "\t" seen[order[i]] }'
}

storage() {
  local roots
  roots=$({ printf '%s\n' /bulk /fast; while IFS= read -r p; do pool_root "$p"; done < <(pool_names); } | jq -R . | jq -sc 'unique')
  incus query "/1.0/instances/$1" | jq -r --argjson roots "$roots" '.expanded_devices | to_entries[]
    | select(.value.type == "disk" and .value.path != "/")
    | [ .key,
        (if (.value.pool // "") != "" then "fast"
         elif ((.value.source // "") as $s | any($roots[]; . as $r | $s | startswith($r + "/shares/"))) then "shares"
         elif ((.value.source // "") as $s | any($roots[]; . as $r | $s | startswith($r + "/sensitive/"))) then "sensitive"
         else "other" end),
        (if (.value.pool // "") != "" then "volume " + .value.source else .value.source end),
        .value.path,
        (if .value.readonly == "true" then "read" else "write" end)
      ] | @tsv' |
    # last column: upload cache of the share (on, off, emptying), "-" where there is none.
    # Shown only; it is switched per share in hs share <share> perm.
    while IFS=$'\t' read -r dev kind source path access; do
      cache=-
      case "$kind" in
        shares|sensitive)
          cache=$(bash "$here/share-cache.sh" --state "$source" 2>/dev/null | cut -f1 || true)
          [ "${cache:-unsupported}" != unsupported ] || cache=- ;;
      esac
      printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$dev" "$kind" "$source" "$path" "$access" "$cache"
    done
}

if [ $# -eq 0 ] || [ "$1" = --list ]; then
  if $plain || [ $# -eq 0 ]; then
    # without the last two columns (memory in use, CPU time), which only the interface reads
    { thead 'Name' 'Type' 'State' 'IPv4' 'RAM' 'CPU' 'Autostart' 'MAC pinned' 'Docker' 'Disk' 'Snapshots' 'Last'; list | cut -f1-12; } | table
  else
    list
  fi
  exit 0
fi


# ── network profiles an instance can be created on (the interface's create dialog): name, network or bridge, description ──
if [ "$1" = --profiles ]; then
  incus profile list -f json | jq -r '.[] | (.devices // {}) as $d | ([$d[] | select(.type == "nic")] | first) as $nic | select($nic != null)
    | [.name, ($nic.network // $nic.parent // "-"), ((.description // "-") | gsub("[\t\n]"; " "))] | @tsv'
  exit 0
fi

# ── create ──
if [ "$1" = --create ]; then
  [ $# -ge 2 ] || usage
  name="$2"; shift 2
  valid_name "$name"
  vm=false; docker=false; ram=""; cpu=""; disk=""; ip=""; profile=""; pool=""; iso=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --vm)     vm=true; shift ;;
      --docker) docker=true; shift ;;
      --ram)    number RAM "$2"; ram="$2"; shift 2 ;;
      --cpu)    number CPU "$2"; cpu="$2"; shift 2 ;;
      --disk)   number Disk "$2"; disk="$2"; shift 2 ;;
      --ip)     ip="$2"; shift 2 ;;
      --profile) profile="$2"; shift 2 ;;      # the profile of another VLAN than the default one
      --pool)   pool="$2"; shift 2 ;;          # the Incus storage pool of the root disk
      --iso)    iso="$2"; shift 2 ;;           # an installer image: an empty VM that boots from it
      *) usage ;;
    esac
  done
  $dry || ilock_hold "$name"   # before the question whether it exists: that and the create are one step
  if incus info "$name" >/dev/null 2>&1; then fail "$(t "'%s' already exists." "$name")"; fi
  [ -z "$iso" ] || $vm || fail "An installer image (ISO) is for a virtual machine only."
  [ -z "$iso" ] || [ -f "$iso" ] || $dry || fail "$(t "The image '%s' does not exist." "$iso")"
  if [ -n "$pool" ] && ! $dry; then
    incus storage show "$pool" >/dev/null 2>&1 || fail "$(t "There is no storage pool called '%s'. Known: %s" "$pool" "$(incus storage list -f csv -c n | tr '\n' ' ')")"
  fi

  opts=(-c boot.autostart=true)
  if $vm; then
    # a VM gets its memory and disk reserved, so it needs explicit sizes
    opts+=(--vm)
    ram=${ram:-2048}; cpu=${cpu:-2}; disk=${disk:-20}
    $docker && note "Docker runs in a VM without extra settings."
  elif $docker; then
    opts+=(-c security.nesting=true -c security.syscalls.intercept.mknod=true -c security.syscalls.intercept.setxattr=true)
  fi
  [ -z "$ram" ]  || opts+=(-c "limits.memory=${ram}MiB")
  [ -z "$cpu" ]  || opts+=(-c "limits.cpu=$cpu")
  if [ -n "$profile" ]; then
    incus profile show "$profile" >/dev/null 2>&1 || fail "$(t "There is no network (profile) called '%s'. Known: %s" "$profile" "$(incus profile list -f csv -c n | tr '\n' ' ')")"
    opts+=(--profile "$profile")
  fi

  # fail on a taken or unsuitable address before anything is created
  if [ -n "$ip" ] && ! $dry; then
    bash "$here/unifi.sh" set-ip 00:00:00:00:00:00 "$ip" "$name" --dry-run >/dev/null
  fi
  # Created first, started last: the disk size has to be set before the first
  # start (a VM formats its disk then; the root disk comes from the profile,
  # so it is overridden for this instance), and the MAC of a VM can only be
  # pinned while it is stopped.
  [ -z "$pool" ] || opts+=(-s "$pool")
  if [ -n "$iso" ]; then
    run ict init --empty "$name" "${opts[@]}"
  else
    run ict init images:debian/13 "$name" "${opts[@]}"
  fi
  if [ -z "$disk" ]; then :
  elif [ -n "$pool" ]; then run ict config device set "$name" root "size=${disk}GiB"   # with -s the root disk is the instance's own device already
  else run ict config device override "$name" root "size=${disk}GiB"; fi
  [ -z "$iso" ] || run ict config device add "$name" install disk "source=$iso" boot.priority=10 readonly=true
  run bash "$here/mac.sh" "$name"
  run ict start "$name"
  if [ -n "$ip" ]; then
    fix_ip "$name" "$ip"
  else
    $dry || { ok "$(t "'%s' is created and running." "$name")"
              next_step "$(t "give it a fixed IP (hs ct %s ip, or by hand in UniFi), then restart '%s'." "$name" "$name")"; }
  fi
  exit 0
fi

# ── everything else works on one existing instance ──
ct="$1"; shift
[ $# -ge 1 ] || usage
if $words; then
  check_words "$ct" "$@"
  [ "$1" != --autostart ] || set -- --set "autostart=$2"
fi
# Every change takes the lock before the first question about the instance, a delete also before it asks for the typed name.
changes=false
case "$1" in
  --snapshot|--restore|--delete-snapshot|--update|--add-storage|--remove-storage|--set|--start|--stop|--restart|--delete) $dry || changes=true ;;
esac
# a word that cannot name an instance is not locked here, so that one that does not exist is still answered as such
if $changes && ilock_valid_name "$ct"; then ilock_hold "$ct"; fi
incus info "$ct" >/dev/null 2>&1 || fail_fix "$(t "'%s' does not exist." "$ct")" "hs ct list"
# what Incus knows under such a word (remote:name) has no lock, so it is not changed
if $changes; then ilock_check_name "$ct"; fi
is_vm=false
[ "$(incus query "/1.0/instances/$ct" | jq -r .type)" = virtual-machine ] && is_vm=true

case "$1" in
  --storage)
    storage "$ct" ;;

  --users)
    users "$ct" ;;

  --snapshots)
    incus query "/1.0/instances/$ct/snapshots?recursion=1" |
      jq -r '.[] | [ (.name | sub(".*/"; "")), (.created_at | .[0:16] | sub("T"; " ")) ] | @tsv' ;;

  --snapshot)
    label="${2:-manual-$(date +%Y%m%d-%H%M)}"
    run ict snapshot create "$ct" "$label" ;;

  --restore)
    [ $# -ge 2 ] || usage
    # ZFS can only go back to the newest snapshot: newer ones have to go first
    newer=$(incus query "/1.0/instances/$ct/snapshots?recursion=1" |
      jq -r --arg t "$2" '[.[] | .name | sub(".*/"; "")] | (index($t)) as $i
        | if $i == null then error("no snapshot " + $t) else .[$i + 1:][] end') ||
      fail "$(t "'%s' has no snapshot called '%s'." "$ct" "$2")"
    owner=$(instance_owner "$ct")
    for n in $newer; do
      $dry && echo "  (newer snapshot, must be deleted to go back further:)"
      run ict snapshot delete "$ct" "$n"
    done
    run ict snapshot restore "$ct" "$2"
    if ! $dry; then
      if [ -n "$owner" ] && [ -z "$(instance_owner "$ct")" ]; then
        ict config set "$ct" "user.hs.managed_by=$owner"
        note "$(t "The snapshot was older than the lock: '%s' belongs to %s again." "$ct" "$owner")"
      fi
      ok "$(t "'%s' is back at '%s'. Attached storage (shares, volumes) is not part of a snapshot." "$ct" "$2")"
    fi ;;

  --delete-snapshot)
    [ $# -ge 2 ] || usage
    run ict snapshot delete "$ct" "$2" ;;

  --update)
    label="before-update-$(date +%Y%m%d-%H%M)"
    run ict snapshot create "$ct" "$label"
    # a container with its own `update` command uses it; otherwise update the system packages
    if incus exec "$ct" -- sh -c 'command -v update' >/dev/null 2>&1; then
      run ict exec "$ct" -- update
    else
      run ict exec "$ct" -- sh -c 'apt-get update && apt-get -y full-upgrade'
    fi
    $dry || note "$(t "If something broke: restore the snapshot '%s'." "$label")" ;;

  --add-storage)
    [ $# -ge 4 ] || usage
    refuse_if_locked "$ct" "$(t 'adding a device')"
    kind="$2"; sname="$3"; path="$4"; readonly=false; as=""; apool=""
    shift 4
    while [ $# -gt 0 ]; do
      case "$1" in
        -s|--pool)  [ $# -ge 2 ] || usage; apool="$2"; shift 2 ;;
        --readonly) readonly=true; shift ;;
        --as)       [ $# -ge 2 ] || usage; as="$2"; shift 2 ;;
        *) ! $words || refuse_word "$1"; usage ;;
      esac
    done
    if $words; then   # an option that this kind of storage would ignore
      case "$kind" in   # share folders take --as, a volume takes -s
        shares|sensitive) [ -z "$apool" ] || refuse_word -s ;;
        *) [ -z "$as" ] || refuse_word --as ;;
      esac
    fi
    [ -z "$as" ] || [[ "$as" =~ ^[0-9]+:[0-9]+$ ]] || fail "$(t "--as expects <uid>:<gid>, got '%s'" "$as")"
    [[ "$sname" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || fail "$(t "invalid storage name '%s'" "$sname")"
    [[ "$path" == /* ]] || fail "$(t "the path in the container must start with / (got '%s')" "$path")"
    if incus config device get "$ct" "$sname" type >/dev/null 2>&1; then
      fail "$(t "'%s' already has a device called '%s'." "$ct" "$sname")"
    fi
    case "$kind" in
      fast)
        # a volume on an apps pool: survives the instance, can be snapshotted on its own
        if [ -z "$apool" ]; then apool=$(pool_default apps) || fail "$(t 'There is no apps pool to put a volume on.')"; fi
        ipool=$(pool_incus "$apool") || fail "$(t "'%s' is not an apps pool. Known: %s" "$apool" "$(pool_names apps | tr '
' ' ')")"
        incus storage volume show "$ipool" "$sname" >/dev/null 2>&1 || run ict storage volume create "$ipool" "$sname"
        run ict storage volume attach "$ipool" "$sname" "$ct" "$sname" "$path"
        ;;
      shares|sensitive)
        if $is_vm; then
          fail "Bulk folders can't be passed into a VM this way. Mount the Samba share inside the VM instead."
        fi
        share_args=("$sname")
        [ "$kind" = sensitive ] && share_args+=(--sensitive)
        stier=$(share_tier "$sname" 2>/dev/null || true)
        [ "$(pool_role "$stier" 2>/dev/null || true)" != apps ] || share_args+=(--pool "$stier")
        share_args+=(--ct "$ct" "$path")
        [ -z "$as" ] || share_args+=(--as "$as")
        before=$(incus config get "$ct" raw.idmap)
        run bash "$here/create-share.sh" "${share_args[@]}"
        # a changed user mapping only takes effect after a restart
        if $dry; then
          [ -z "$as" ] || echo "  incus restart $ct        (if the user mapping changed)"
        elif [ "$before" != "$(incus config get "$ct" raw.idmap)" ]; then
          ict restart "$ct"
        fi
        ;;
      *) fail "$(t "unknown kind '%s' (fast, shares, sensitive)" "$kind")" ;;
    esac
    $readonly && run ict config device set "$ct" "$sname" readonly=true
    # a volume (kind fast) says at once whether the backup takes it; nothing here may fail the add
    if [ "$kind" = fast ] && ! $dry; then bash "$here/backup-volumes.sh" membership "$ipool/$sname" 2>/dev/null || true; fi
    exit 0 ;;

  --remove-storage)
    [ $# -ge 2 ] || usage
    refuse_if_locked "$ct" "$(t 'removing a device')"
    run ict config device remove "$ct" "$2"
    $dry || ok "Detached. The data itself was not deleted."
    ;;

  --set)
    shift
    [ $# -ge 1 ] || usage
    # every lock check comes before the first change, so a refused key leaves the others unapplied
    for kv in "$@"; do
      key=${kv%%=*}; val=${kv#*=}
      case "$key" in
        autostart) case "$val" in on|yes|off|no) ;; *) fail "$(t "autostart must be on or off, got '%s'" "$val")" ;; esac ;;
        docker) [ "$val" = yes ] || refuse_if_locked "$ct" "docker=no" ;;
        disk)
          number Disk "$val"
          if [ -n "$(instance_owner "$ct")" ]; then
            cur=$(incus query "/1.0/instances/$ct" | jq -r '.expanded_devices.root.size // ""')
            { [[ "$cur" =~ ^([0-9]+)GiB$ ]] && [ "$val" -ge "${BASH_REMATCH[1]}" ]; } || refuse_if_locked "$ct" "$(t 'a smaller disk')"
          fi ;;
      esac
    done
    for kv in "$@"; do
      key=${kv%%=*}; val=${kv#*=}
      case "$key" in
        ram)
          if [ "$val" = none ]; then run ict config unset "$ct" limits.memory
          else number RAM "$val"; run ict config set "$ct" "limits.memory=${val}MiB"; fi ;;
        cpu)
          if [ "$val" = none ]; then run ict config unset "$ct" limits.cpu
          else number CPU "$val"; run ict config set "$ct" "limits.cpu=$val"; fi ;;
        disk)
          number Disk "$val"
          if incus config device get "$ct" root size >/dev/null 2>&1 && [ -n "$(incus config device show "$ct" | grep -A0 '^root:' || true)" ]; then
            run ict config device set "$ct" root "size=${val}GiB"
          else
            run ict config device override "$ct" root "size=${val}GiB"
          fi ;;
        ip)
          fix_ip "$ct" "$val" ;;
        autostart)
          # on = the key is true; off = the key is UNSET (Incus then restores the last state), never "false"
          case "$val" in
            on|yes)  run ict config set "$ct" boot.autostart=true ;;
            off|no)  run ict config unset "$ct" boot.autostart ;;
          esac ;;
        docker)
          if $is_vm; then note "A VM needs no Docker setting."; continue; fi
          for k in security.nesting security.syscalls.intercept.mknod security.syscalls.intercept.setxattr; do
            if [ "$val" = yes ]; then run ict config set "$ct" "$k=true"; else run ict config unset "$ct" "$k"; fi
          done
          $dry || note "$(t "Restart '%s' for the Docker setting to take effect." "$ct")" ;;
        *) fail "$(t "unknown setting '%s'" "$key")" ;;
      esac
    done ;;

  --start)   run ict start "$ct" ;;
  --stop)
    run ict stop "$ct"
    # --keep-off: also take the instance out of the boot start (the key is unset, see --set autostart)
    if [ "${2:-}" = --keep-off ]; then run ict config unset "$ct" boot.autostart; fi ;;
  --restart) run ict restart "$ct" ;;

  --delete)
    refuse_if_locked "$ct" "$(t 'deleting it')"
    if $dry; then
      echo "Delete '$ct' with all its snapshots. Attached storage stays:"
      storage "$ct" | awk -F'\t' '{ printf "  %s -> %s\n", $3, $4 }'
      echo "  incus delete -f $ct"; exit 0
    fi
    warn "$(t "Delete '%s' with all its snapshots. Attached storage stays:" "$ct")"
    while IFS=$'\t' read -r _ _ src dpath _; do note "$src -> $dpath"; done < <(storage "$ct")
    note "$(t 'An app from a package is removed with its route and address, and you choose to keep or delete its data, in the app catalog (Remove) or with hs sys apps plan remove %s.' "$ct")"
    if ! $yes; then
      danger "$(t "'%s' and its snapshots are deleted for good." "$ct")"
      confirm_name "$ct" "the instance" || fail "cancelled"
    fi
    mac=$(incus query "/1.0/instances/$ct" | jq -r '.expanded_devices.eth0.hwaddr // empty')
    ict delete -f "$ct"
    # give its address back, if UniFi is connected
    unifi_left=false
    if [ -n "$mac" ] && [ -r /var/lib/hs/unifi ]; then
      bash "$here/unifi.sh" clear-ip "$mac" 2>/dev/null || { unifi_left=true; warn "The fixed IP in UniFi could not be given back."; }
    elif [ -L /var/lib/hs/unifi ]; then unifi_left=true; warn "The vault is closed: run hs unlock"; fi
    if $unifi_left; then ok "Deleted. Remove its fixed IP in UniFi by hand, and any Zoraxy rule that pointed to it."
    else ok "Deleted. Remove any Zoraxy rule that pointed to it."; fi
    ;;

  *) usage ;;
esac

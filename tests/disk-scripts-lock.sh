#!/usr/bin/env bash
# hs disk detach|attach, recover|recover-finish and hs share parity skip|keep hold the storage lock while they run the mount script, and what that
# script leaves running (mergerfs) does not keep it; nor does the progress sleep of a recovery. A stand-in for bulk-mount.sh notes whether the lock is
# held and leaves a long-lived process behind. photorec itself still gets the lock: hs disk recover-finish only knows from the lock that it still runs.
# No root: mount, umount, mountpoint, blockdev and friends are stand-ins. Needs flock and /proc. tests/pool-mount-lock.sh does the same for hs pool.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! have flock || [ ! -d /proc/self/fd ]; then skip "needs flock and /proc"; finish; exit $?; fi
export HS_PLAIN=1 HS_LANG=en HS_CALLER=ui HS_LIVE_LOG=$WORK/live
unset HS_GUIDED_TTY
export HS_LOCK=$WORK/lock HS_LOCK_ADMIN=$WORK/admin HS_STATE_DIR=$WORK/state HS_RAW_POOL=$WORK/rawpool HS_BULK=$WORK/bulk
export HS_DISKS_ROOT=$WORK/disks HS_BULK_BASE=$WORK/disks HS_DETACHED_ROOT=$WORK/detached
mkdir -p "$WORK/bin" "$WORK/disks/data-03" "$WORK/disks/data-04" "$HS_STATE_DIR"

standin() { printf '#!/usr/bin/env bash\n%s\n' "$2" > "$WORK/bin/$1"; chmod +x "$WORK/bin/$1"; }
cat > "$WORK/bulkmount" <<STANDIN
#!/usr/bin/env bash
if flock -n "$WORK/lock" true; then echo free; else echo held; fi >> "$WORK/during"
sleep 120 </dev/null >/dev/null 2>&1 &
echo \$! >> "$WORK/daemons"
STANDIN
chmod +x "$WORK/bulkmount"; export HS_BULK_MOUNT=$WORK/bulkmount
kill_daemons() { local d; while read -r d; do kill "$d" 2>/dev/null || true; done < <(cat "$WORK/daemons" 2>/dev/null); }
trap 'kill_daemons; cleanup' EXIT
reset() { kill_daemons; rm -f "$WORK/daemons" "$WORK/during" "$WORK/fail-umount" "$WORK/fail-mount"; }

checks() {   # checks <what>: after one run of a command that runs the mount script once
  local what=$1 d fd holds=no alive=0
  check_eq "$what: the mount script ran" 1 "$(grep -c . "$WORK/daemons" 2>/dev/null)"
  check_eq "$what: the command held the lock while it ran" held "$(cat "$WORK/during" 2>/dev/null)"
  while read -r d; do
    ! kill -0 "$d" 2>/dev/null || alive=$((alive + 1))
    for fd in "/proc/$d/fd"/*; do [ ! "$fd" -ef "$HS_LOCK" ] || holds=yes; done
  done < <(cat "$WORK/daemons" 2>/dev/null)
  check_eq "$what: the process it left still runs" 1 "$alive"
  check_eq "$what: that process has no descriptor of the lock" no "$holds"
  check "$what: the lock is free after the command" flock -n "$HS_LOCK" true
}
run() { rc=0; out=$(timeout 60 bash "$SCRIPTS/$1" "${@:2}" </dev/null 2>&1) || rc=$?; }

echo "-- share parity (a stand-in bulk-mount.sh; no mounts)"
export HS_SETTINGS_DIR=$WORK/settings HS_BULK_TYPE_FILE=$WORK/bulk-type
export HS_PARITY_SKIP=$WORK/parity-skip HS_PARITY_LIMITS=$WORK/parity-limits HS_SYNC_REFUSED=$WORK/sync-refused
mkdir -p "$HS_BULK/shares/media/downloads" "$HS_SETTINGS_DIR"; echo snapraid > "$WORK/bulk-type"
reset; run share-parity.sh media parity skip downloads --yes
check_eq "parity skip: exit 0" 0 "$rc"
checks "parity skip"
reset; run share-parity.sh media parity keep downloads
check_eq "parity keep: exit 0" 0 "$rc"
checks "parity keep"

# from here on the system tools are stand-ins: every folder is a mounted disk
export PATH=$WORK/bin:$PATH
standin mountpoint 'exit 0'
standin setfattr 'exit 0'
standin umount "[ ! -e '$WORK/fail-umount' ]"
standin mount "[ ! -e '$WORK/fail-mount' ]"
standin blockdev 'exit 0'
standin blkid 'exit 0'
standin findmnt 'exit 0'
standin df 'echo Avail; echo 99999999999'

echo "-- detach and attach"
detach() { reset; rm -rf "$HS_STATE_DIR/detached"; [ -z "$1" ] || : > "$WORK/$1"; run disk-detach.sh start detach data-04 --confirm data-04; }
detach fail-umount
check_eq "detach, disk in use: refused" 1 "$rc"
check_match "detach, disk in use: says so" "is in use" "$out"
checks "detach, disk in use"
detach fail-mount
check_eq "detach, mount fails: refused" 1 "$rc"
check_match "detach, mount fails: says so" "could not be mounted at" "$out"
checks "detach, mount fails"
mkdir -p "$HS_STATE_DIR/detached"; date +%s > "$HS_STATE_DIR/detached/data-04"
reset; run disk-detach.sh start attach data-04
check_eq "attach: exit 0" 0 "$rc"
checks "attach"

echo "-- recover and recover-finish"
truncate -s 64M "$WORK/disk.img"; export HS_RECOVER_DEV=$WORK/disk.img
standin photorec 'exit 0'
export HS_PHOTOREC=$WORK/bin/photorec
mkdir -p "$HS_STATE_DIR/recovering"; echo data-03 > "$HS_STATE_DIR/recovering/data-04"
reset; run disk-recover.sh finish data-04
check_eq "recover-finish: exit 0" 0 "$rc"
checks "recover-finish"
reset; : > "$WORK/fail-umount"; run disk-recover.sh start data-04 --to data-03 --confirm data-04 --now
check_eq "recover, disk busy: stops" 1 "$rc"
check_match "recover, disk busy: says so" "could not be unmounted" "$out"
checks "recover, disk busy"

# the progress loop: photorec runs for a moment, the sleep between two progress lines (HS_RECOVER_TICK=7) is a stand-in that looks at itself
reset
real_sleep=$(command -v sleep)
standin sleep "if [ \"\$1\" = 7 ]; then
  holds=no; for fd in /proc/\$\$/fd/*; do [ ! \"\$fd\" -ef '$WORK/lock' ] || holds=yes; done
  echo \$holds >> '$WORK/sleep-holds'
  if flock -n '$WORK/lock' true; then echo free; else echo held; fi >> '$WORK/during'
  exec '$real_sleep' 0.3
fi
exec '$real_sleep' \"\$@\""
standin photorec "'$real_sleep' 1"
export HS_RECOVER_TEST=1 HS_RECOVER_TICK=7
run disk-recover.sh start data-04 --to data-03 --confirm data-04 --now
check_eq "recover: exit 0" 0 "$rc"
check_eq "recover: the progress sleep has no descriptor of the lock" no "$(sort -u "$WORK/sleep-holds" 2>/dev/null)"
check_eq "recover: the command holds the lock during the search" held "$(sort -u "$WORK/during" 2>/dev/null)"
check "recover: the lock is free after the command" flock -n "$HS_LOCK" true

finish

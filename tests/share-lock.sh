#!/usr/bin/env bash
# The storage lock of the share commands (hs share cleanup|rename|restore-kept|parity, delete, purge): every one takes it through
# scripts/lib/bulklock.sh, so a script started by a holder does not wait for it (ADR 0038 JR39); on its own each still takes it, and
# a lock that stays taken gives the text and the exit code it always gave. Real processes and real flock (needs Linux), stand-ins for
# Samba, ZFS, Incus and the mount script. No root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! have flock || [ ! -r /proc/self/fdinfo/0 ]; then skip "no flock or no /proc/self/fdinfo (Linux only): share locks not run"; finish; exit $?; fi
if ! have jq; then skip "jq is not installed: share locks not run"; finish; exit $?; fi
# shellcheck source=tests/lib-standins.sh
. "$(dirname "$0")/lib-standins.sh"
rm "$BIN/flock"   # the lock is what is tested here: the real one
export HS_PLAIN=1 HS_LANG=en HS_CALLER=ui HS_LIVE_LOG=$WORK/live HS_DELETE_STAMP=20261008
unset HS_GUIDED_TTY HS_BULK_HELD HS_ILOCK_HELD
export HS_LOCK=$WORK/lock HS_LOCK_ADMIN=$WORK/admin HS_BULK_PAUSE=$WORK/paused HS_STATE_DIR=$WORK/state HS_MACHINE_FILE=$WORK/no-machine.toml
export HS_BULK=$WORK/bulk HS_LOCKED_FLAG=$WORK/no-flag HS_MNT_BULK=$WORK/mnt HS_BULK_TYPE_FILE=$WORK/bulk-type HS_NET=$BIN/net HS_ZFS=$BIN/zfs HS_INCUS=$BIN/incus
export HS_SETTINGS_DIR=$WORK/settings HS_PARITY_SKIP=$WORK/parity-skip HS_PARITY_LIMITS=$WORK/parity-limits HS_SYNC_REFUSED=$WORK/sync-refused
export WORK SCRIPTS
mkdir -p "$HS_STATE_DIR" "$HS_SETTINGS_DIR" "$HS_BULK/shares/media/downloads" "$HS_BULK/sensitive"

# during: what an outsider sees of the lock while a stand-in changes something
cat > "$WORK/during.sh" <<'FAKE'
if flock -n "$HS_LOCK" true; then echo free; else echo held; fi >> "$WORK/during"
FAKE
cat > "$BIN/stub-net.sh" <<'FAKE'
case "$*" in
  "conf listshares") printf 'docs\nmedia\n' ;;
  "conf getparm docs path") echo "$HS_BULK/shares/docs" ;;
  "conf getparm gone path") echo "$HS_BULK/shares/gone" ;;
  "conf showshare docs") printf '[docs]\n\tpath = %s/shares/docs\n' "$HS_BULK" ;;
  "conf showshare"*|"conf getparm"*) exit 1 ;;
  "conf delshare docs.deleted"*) ;;   # after the rename, which is where the lock was held
  "conf delshare"*) . "$WORK/during.sh" ;;
esac
exit 0
FAKE
cat > "$BIN/stub-zfs.sh" <<'FAKE'
case "$*" in
  "list -H -o name "*/shares/docs|"list -H -o name fast/shares/old.deleted-20261001") ;;
  "destroy"*|"rename"*) . "$WORK/during.sh" ;;
  *) exit 1 ;;
esac
FAKE
mkdir -p "$HS_BULK/shares/docs"
cat > "$WORK/sync" <<'FAKE'
#!/usr/bin/env bash
. "$WORK/during.sh"
FAKE
cat > "$WORK/bulkmount" <<'FAKE'
#!/usr/bin/env bash
. "$WORK/during.sh"
sleep 60 </dev/null >/dev/null 2>&1 &
echo $! >> "$WORK/daemons"
FAKE
chmod +x "$WORK/sync" "$WORK/bulkmount"
export HS_SYNC_SHARES=$WORK/sync HS_BULK_MOUNT=$WORK/bulkmount
kill_daemons() { local d; while read -r d; do kill "$d" 2>/dev/null || true; done < <(cat "$WORK/daemons" 2>/dev/null); rm -f "$WORK/daemons"; }
trap 'kill_daemons; cleanup' EXIT

# the folders and the settings each command needs, made anew before every run
reset() {
  kill_daemons; rm -rf "$WORK/during" "$HS_MNT_BULK" "$HS_PARITY_SKIP"; : > "$LOG"
  mkdir -p "$HS_MNT_BULK/data-01/shares/kept.deleted-20261001"
  echo snapraid > "$HS_BULK_TYPE_FILE"
}
# what | script and arguments | what shows that it did its work (in the output)
COMMANDS=(
  "delete a share whose folder is gone|share-delete.sh gone|already gone"
  "delete a share (it runs the rename)|share-delete.sh docs|is deleted"
  "rename|manage-shares.sh docs --rename newdocs|Done:"
  "cleanup|share-cleanup.sh --yes|removed"
  "purge|share-purge.sh old.deleted-20261001|gone for good"
  "restore a kept folder|share-undelete.sh kept.deleted-20261001|is back as"
  "parity skip|share-parity.sh media parity skip downloads --yes|left out of the parity"
)
prepare() {   # prepare <script and arguments>
  reset
  case $1 in
    share-cleanup.sh*)
      printf 'ghost\n' > "$WORK/listed"
      printf '#!/usr/bin/env bash\ncase "$*" in "conf listshares") cat "$WORK/listed" ;; "conf getparm ghost path") echo "$HS_BULK/shares/ghost" ;; "conf delshare"*) . "$WORK/during.sh" ;; esac\n' > "$WORK/net-cleanup"
      chmod +x "$WORK/net-cleanup" ;;
    share-delete.sh*|manage-shares.sh*) echo zfs > "$HS_BULK_TYPE_FILE" ;;
  esac
}
# run <how> <script and arguments>: on its own, or by a script that holds the storage lock. Never longer than 30 s. Sets out and rc.
run() {
  local how=$1 net=$HS_NET
  local -a cmd
  read -r -a cmd <<<"$2"
  [ "${cmd[0]}" != share-cleanup.sh ] || net=$WORK/net-cleanup
  rc=0
  if [ "$how" = alone ]; then
    out=$(HS_NET=$net timeout 30 bash "$SCRIPTS/${cmd[0]}" "${cmd[@]:1}" </dev/null 2>&1) || rc=$?
  else
    out=$(HS_NET=$net timeout 30 bash -c '. "$SCRIPTS/lib/bulklock.sh"; bulk_lock_wait 5 || exit 9
      script=$1; shift; bash "$SCRIPTS/$script" "$@"; rc=$?
      ! flock -n "$HS_LOCK" true || echo "THE HOLDER LOST THE LOCK"
      exit "$rc"' holder.sh "${cmd[@]}" </dev/null 2>&1) || rc=$?
  fi
}
no_child_keeps_it() {   # no_child_keeps_it <what>: nothing that still runs has the lock open
  local d fd holds=no
  while read -r d; do
    for fd in "/proc/$d/fd"/*; do [ ! "$fd" -ef "$HS_LOCK" ] || holds=yes; done
  done < <(cat "$WORK/daemons" 2>/dev/null)
  check_eq "$1: what it left running has no descriptor of the lock" no "$holds"
  check "$1: the lock is free afterwards" flock -n "$HS_LOCK" true
}

for how in alone nested; do
  echo "-- $([ $how = alone ] && echo 'on its own: each takes the lock' || echo 'started by a holder: none of them waits for it')"
  for row in "${COMMANDS[@]}"; do
    IFS='|' read -r what command proof <<<"$row"
    prepare "$command"
    t0=$SECONDS
    run "$how" "$command"
    check_eq "$what ($how): exit 0" 0 "$rc"
    check_match "$what ($how): it did its work" "$proof" "$out"
    check "$what ($how): without waiting" test $((SECONDS - t0)) -le 15
    check_eq "$what ($how): the lock was held while it changed things" held "$(sort -u "$WORK/during" 2>/dev/null)"
    check_eq "$what ($how): the holder kept its lock" 0 "$(grep -c 'LOST THE LOCK' <<<"$out")"
    no_child_keeps_it "$what ($how)"
  done
done

echo "-- a lock that stays taken: the same waits, texts and exit codes"
# a stand-in that notes how long it was asked to wait and says "still taken" at once
mkdir -p "$WORK/busy"
printf '#!/usr/bin/env bash\necho "$*" >> "$WORK/waited"\nexit 1\n' > "$WORK/busy/flock"
chmod +x "$WORK/busy/flock"
busy() {   # busy <what> <script and arguments> <wait> <exit code> <text>
  prepare "$2"
  rm -f "$WORK/waited"
  PATH=$WORK/busy:$PATH run alone "$2"
  check_eq "$1: waits $3 s" "-w $3 9" "$(cat "$WORK/waited" 2>/dev/null)"
  check_eq "$1: exit $4" "$4" "$rc"
  check_match "$1: the text" "$5" "$out"
  check_eq "$1: nothing was changed" "" "$(cat "$WORK/during" 2>/dev/null)"
}
busy delete "share-delete.sh gone" 600 1 '^Parity sync, cache mover or a rename is running, try again later\.$'
busy rename "manage-shares.sh docs --rename newdocs" 600 1 'Parity sync or cache mover is running, try again later\.$'
busy cleanup "share-cleanup.sh --yes" 600 1 'Parity sync, cache mover or a rename is running, try again later\.$'
busy purge "share-purge.sh old.deleted-20261001" 600 1 '^Parity sync or cache mover is running, try again later\.$'
busy restore "share-undelete.sh kept.deleted-20261001" 600 1 '^Parity sync or cache mover is running, try again later\.$'
# the parity setting is saved and the command goes on: only the SnapRAID config waits for the lock
busy parity "share-parity.sh media parity skip downloads --yes" 120 0 'The SnapRAID config could not be written now \(a sync is running\?\)'
check "parity: the mount script was not run" test ! -e "$WORK/daemons"

echo "-- the order: an instance lock held, the storage lock not (a refusal, not the busy warning)"
prepare "share-parity.sh"
rc=0
out=$(timeout 30 bash -c '. "$SCRIPTS/lib/ilock.sh"; ilock_hold web; bash "$SCRIPTS/share-parity.sh" media parity skip downloads --yes' </dev/null 2>&1) || rc=$?
check_eq "parity under an instance lock: refused, exit 1" 1 "$rc"
check_match "parity under an instance lock: the order is named" "asks for the storage lock while it already holds 'web'" "$out"
check_eq "parity under an instance lock: it is not the warning of a busy lock" 0 "$(grep -c 'a sync is running' <<<"$out")"
check "parity under an instance lock: the mount script was not run" test ! -e "$WORK/daemons"

echo "-- no share command takes the lock past the library"
check_eq "no raw take in them" "" "$(grep -lE 'hs-bulk\.lock|flock ' "$SCRIPTS"/share-{cleanup,delete,parity,purge,undelete}.sh "$SCRIPTS/manage-shares.sh" || true)"

finish

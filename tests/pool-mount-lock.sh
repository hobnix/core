#!/usr/bin/env bash
# snapraid layout: hs pool replace, remove, convert and close --drain hold the storage lock while they run the mount script, and what that script
# leaves running (mergerfs) does not keep it. The real manage-pool.sh from a copy of scripts/ in which bulk-mount.sh is a stand-in: it runs the
# real one, notes whether the lock is held, and leaves a long-lived process behind. tests/bulk-sync-skip.sh has the same check for bulk-sync.sh.
set -uo pipefail
. "$(dirname "$0")/lib.sh"
need_root
for t in mergerfs snapraid rsync; do have "$t" || { skip "$t is not installed"; finish; exit $?; }; done
have setfattr || { skip "setfattr (package attr) is not installed"; finish; exit $?; }
mkdir -p /etc/hs /var/lib/hs /var/lib/snapraid
made_user=false
id adminuser >/dev/null 2>&1 || { useradd -M -s /usr/sbin/nologin adminuser && made_user=true; }
echo snapraid > /etc/hs/bulk-type
rm -f /var/lib/hs/removals /var/lib/snapraid/members /var/lib/snapraid/snapraid.content*
export BULK_MINFREESPACE=1M HS_TEST_LOOP=1 HS_PLAIN=1 HS_STATE_DIR=$WORK/state
export HS_LOCK=$WORK/lock HS_LOCK_ADMIN=$WORK/admin HS_BULK_PAUSE=$WORK/paused HS_BULK_CLOSED=$WORK/closed

mkdir -p "$WORK/tree"; cp -a "$SCRIPTS" "$WORK/tree/scripts"
tree=$WORK/tree/scripts
mv "$tree/bulk-mount.sh" "$tree/bulk-mount.real.sh"
cat > "$tree/bulk-mount.sh" <<STANDIN
#!/usr/bin/env bash
if flock -n "$WORK/lock" true; then echo free; else echo held; fi >> "$WORK/during"
bash "\$(dirname "\$0")/bulk-mount.real.sh" "\$@" || exit
sleep 120 </dev/null >/dev/null 2>&1 &
echo \$! >> "$WORK/daemons"
STANDIN
pool() { bash "$tree/manage-pool.sh" "$@"; }

for d in d1 d2 d3; do mkloop "$d" 400M >/dev/null; done
mkloop p1 600M >/dev/null; mkloop n1 400M >/dev/null
for d in d1 d2 d3; do echo bulk | bash "$SCRIPTS/manage-pool.sh" bulk --role data --disks "ata-TEST_$d" >"$WORK/add-$d.log" 2>&1; done
echo bulk | bash "$SCRIPTS/manage-pool.sh" bulk --role parity --disks ata-TEST_p1 >"$WORK/add-p1.log" 2>&1
check "setup: three data disks and a parity disk" mountpoint -q /mnt/bulk/data-03
check "setup: the parity disk" mountpoint -q /mnt/bulk/parity-1
mkdir -p /bulk/shares/media; echo movie > /bulk/shares/media/m.txt

kill_daemons() { local d; while read -r d; do kill "$d" 2>/dev/null || true; done < <(cat "$WORK/daemons" 2>/dev/null); }
run_case() {   # run_case <what> <name to type> <mount script runs> <text of success> <pool arguments...>
  local what=$1 word=$2 runs=$3 done_text=$4 rc=0 out d fd holds=no alive=0; shift 4
  echo "-- $what"
  rm -f "$WORK/daemons" "$WORK/during"
  out=$(echo "$word" | pool bulk "$@" 2>&1) || rc=$?
  check_eq "$what: exit 0" 0 "$rc"
  check_match "$what: it says it is done" "$done_text" "$out"
  [ "$rc" -eq 0 ] || tail -n 8 <<<"$out" | sed 's/^/   | /'
  check_eq "$what: the mount script ran" "$runs" "$(grep -c . "$WORK/daemons" 2>/dev/null)"
  check_eq "$what: the command held the lock at every run of the mount script" held "$(sort -u "$WORK/during" 2>/dev/null | tr '\n' ' ' | sed 's/ $//')"
  while read -r d; do
    ! kill -0 "$d" 2>/dev/null || alive=$((alive + 1))
    for fd in "/proc/$d/fd"/*; do [ ! "$fd" -ef "$HS_LOCK" ] || holds=yes; done
  done < <(cat "$WORK/daemons" 2>/dev/null)
  check_eq "$what: the processes it left still run" "$runs" "$alive"
  check_eq "$what: none of them has a descriptor of the lock" no "$holds"
  check "$what: the lock is free after the command" flock -n "$HS_LOCK" true
  kill_daemons   # the next case must not meet what this one left
}

run_case "close --drain" data-03 2 "data-03 is empty" --close data-03 --drain
bash "$tree/manage-pool.sh" bulk open data-03 >"$WORK/open.log" 2>&1; kill_daemons
run_case "convert" data-02 1 "data-02 is converted" --convert data-02
bash "$SCRIPTS/bulk-sync.sh" --no-mover --force >"$WORK/sync1.log" 2>&1
check "setup: the parity is synced" test ! -s /var/lib/hs/removals
run_case "replace a data disk" data-02 1 "data-02 is replaced" --replace data-02 --disks ata-TEST_n1
run_case "remove a data disk" data-03 2 "data-03 removed" --remove data-03
bash "$SCRIPTS/bulk-sync.sh" --no-mover --force >"$WORK/sync2.log" 2>&1
run_case "remove the parity disk" parity-1 1 "parity-1 removed" --remove parity-1

kill_daemons
rm -f /etc/hs/bulk-type /var/lib/hs/removals /var/lib/snapraid/members /var/lib/snapraid/snapraid.content*
! $made_user || userdel adminuser 2>/dev/null
finish

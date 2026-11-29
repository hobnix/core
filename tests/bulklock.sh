#!/usr/bin/env bash
# scripts/lib/bulklock.sh: a pool change (hs pool bulk replace/remove) holds the lock for hours; the
# timer's parity sync must skip quietly then (it used to fail on SnapRAID's own lock and send an alarm).
# Temp files only, no root.
set -uo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"; kill $(jobs -p) 2>/dev/null' EXIT
export HS_LOCK=$T/lock HS_LOCK_ADMIN=$T/admin
LIB=$here/scripts/lib/bulklock.sh
fail=0
check() { if [ "$2" = "$3" ]; then echo "ok:   $1"; else echo "FAIL: $1 (got: $3 | want: $2)"; fail=1; fi; }
job()   { bash -c ". '$LIB'; bulk_lock_job ${1:-1}; echo took-it"; }
admin() { bash -c ". '$LIB'; bulk_lock_admin ${2:-5}; sleep ${1:-3}"; }

echo "== a job with nothing running takes the lock"
out=$(job); check "takes it" "took-it" "$out"

echo "== a pool change holds it: the job skips with exit 0"
admin 4 & sleep 1
check "the marker exists while it runs" "yes" "$([ -e "$T/admin" ] && echo yes || echo no)"
out=$(job); rc=$?
check "exit 0 (no alarm)" "0" "$rc"
check "says why" "1" "$(grep -c 'pool change' <<<"$out")"
check "did not take the lock" "0" "$(grep -c took-it <<<"$out")"
out=$(admin 1 1 2>&1); rc=$?
check "a second pool change is refused while the first runs" "1" "$rc"
wait
check "the marker is gone when the pool change ends" "no" "$([ -e "$T/admin" ] && echo yes || echo no)"

echo "== a normal holder (the cache mover): the job waits, then gives up with exit 1"
flock "$T/lock" sleep 4 & sleep 1
out=$(job 1); rc=$?
check "exit 1 after the wait" "1" "$rc"
wait
out=$(job); check "free again afterwards" "took-it" "$out"

# What a nested level does under a holder that took the lock with bulk_lock_job or bulk_lock_admin: it does not inherit the
# lock, it meets its parent like anybody else. Scripts rely on that (a nested sync of a pool change must not sync).
export T
marker() { [ -e "$T/admin" ] && echo yes || echo no; }
held_by() {   # held_by <how the parent takes> <script the parent runs>
  # `exit` last: bash would else become the last command itself, and nobody would hold the lock over the nested one
  bash -c ". '$LIB'; $1 5; $2; exit \$?" 2>&1
}
nested() { echo "bash -c '. \"$LIB\"; $1; echo RAN'"; }

echo "== the real bulk-sync.sh under a pool change: nothing is synced"
mkdir -p "$T/bin"
printf '#!/bin/sh\ncase " $* " in *" sync "*) echo sync >>"$T/snapraid.log" ;; esac\n' >"$T/bin/snapraid"
printf '#!/bin/sh\nexit 0\n' >"$T/bin/mountpoint"   # every data disk counts as mounted
chmod +x "$T/bin/snapraid" "$T/bin/mountpoint"
echo snapraid >"$T/type"; echo "parity $T/parity" >"$T/snapraid.conf"
sync_cmd="env PATH='$T/bin:$PATH' HS_PLAIN=1 HS_BULK_TYPE_FILE='$T/type' HS_SNAPRAID_CONF='$T/snapraid.conf' HS_MACHINE_FILE='$T/no-machine' \
  HS_STATE_DIR='$T/state' HS_DETACHED_DIR='$T/none' HS_RECOVER_DIR='$T/none' HS_SCRUB_STATE='$T/scrub' HS_BULK_PAUSE='$T/paused' \
  timeout 20 bash '$here/scripts/bulk-sync.sh' --no-mover --force"
rm -f "$T/snapraid.log"; bash -c "$sync_cmd" >/dev/null 2>&1
check "control: without a holder it calls snapraid sync" "yes" "$([ -s "$T/snapraid.log" ] && echo yes || echo no)"
rm -f "$T/snapraid.log"
out=$(held_by bulk_lock_admin "$sync_cmd"); rc=$?
check "exit 0 under a pool change" "0" "$rc"
check "it says that nothing is synced" "1" "$(grep -c 'nothing is synced this time' <<<"$out")"
check "snapraid sync is not called" "no" "$([ -e "$T/snapraid.log" ] && echo yes || echo no)"

echo "== nested under a job"
out=$(held_by bulk_lock_job "$(nested 'bulk_lock_job 1')"); rc=$?
check "a nested job waits for its parent and gives up" \
  "1:Another job (the cache mover?) still holds the lock after 1 seconds. Not syncing." "$rc:$out"
out=$(held_by bulk_lock_job "$(nested 'bulk_lock_admin 1'); echo \"rc=\$? marker=\$([ -e '$T/admin' ] && echo yes || echo no)\"")
check "a nested pool change is refused and leaves no marker" \
  "A parity sync or the cache mover is running. Try again in a few minutes.
rc=1 marker=no" "$out"

echo "== nested under a pool change"
out=$(held_by bulk_lock_admin "$(nested 'bulk_lock_job 1')"); rc=$?
check "a nested job skips quietly" "0:A pool change (hs pool bulk) is running: nothing is synced this time." "$rc:$out"
out=$(held_by bulk_lock_admin "$(nested 'bulk_lock_admin 1'); echo \"rc=\$? marker=\$([ -e '$T/admin' ] && echo yes || echo no)\"")
check "a nested pool change is refused and the marker of its parent stays" \
  "A parity sync or the cache mover is running. Try again in a few minutes.
rc=1 marker=yes" "$out"
check "the marker is gone when the parent ends" "no" "$(marker)"

echo "== the parent ends while a nested pool change still waits: the marker is there as long as that one runs"
for parent in bulk_lock_job bulk_lock_admin; do
  rm -f "$T/admin" "$T/nested.pid" "$T/nested.out"
  held_by "$parent" "bash -c 'echo \$\$ >\"$T/nested.pid\"; . \"$LIB\"; bulk_lock_admin 15; echo RAN; sleep 3' >\"$T/nested.out\" 2>&1 & sleep 1" >/dev/null
  sleep 1.5
  check "$parent: it got the lock after the parent" "RAN" "$(cat "$T/nested.out")"
  check "$parent: its marker is there while it runs" "yes" "$(marker)"
  for _ in {1..100}; do [ -d "/proc/$(cat "$T/nested.pid")" ] || break; sleep 0.1; done
  check "$parent: and gone when it ends" "no" "$(marker)"
done

exit $fail

#!/usr/bin/env bash
# bulk-sync.sh skips (exit 0, says why) while a data disk is detached by hand or out for a recovery (a disk that is simply missing still fails: tests/pool.sh);
# `hs sys disk marks` lists both kinds; the health check complains about a recovery that was never finished. No root: knobs instead of the real files.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en HS_CALLER=ui
unset HS_GUIDED_TTY
T=$'\t'
export HS_STATE_DIR=$WORK/state HS_DETACHED_DIR=$WORK/state/detached HS_RECOVER_DIR=$WORK/state/recovering HS_LOCK=$WORK/lock HS_LOCK_ADMIN=$WORK/admin
export HS_BULK_PAUSE=$WORK/paused HS_SYNC_DONE=$WORK/done
export HS_SNAPRAID_MEMBERS=$WORK/members   # the list of the members of the array (not the one of this machine); empty until a case needs it
mkdir -p "$HS_DETACHED_DIR" "$HS_RECOVER_DIR"
echo snapraid > "$WORK/bulk-type"; echo "parity /nonexistent/snapraid.parity" > "$WORK/snapraid.conf"
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SNAPRAID_CONF=$WORK/snapraid.conf
sync_() { rc=0; out=$(timeout 30 bash "$SCRIPTS/bulk-sync.sh" 2>&1 </dev/null) || rc=$?; }

echo "-- the sync skips for a disk that is away on purpose"
echo $(date +%s) > "$HS_DETACHED_DIR/data-04"
sync_
check_eq "detached: exit 0" 0 "$rc"
grep -q "data-04 is detached. Not syncing" <<<"$out" && pass "says which disk and why" || fail "detached: $out"
check "detached: no stamp (the caller must not count it as synced)" test ! -e "$WORK/done"
rm -f "$HS_DETACHED_DIR/data-04"
: > "$HS_RECOVER_DIR/data-05"
sync_
check_eq "recovery: exit 0" 0 "$rc"
grep -q "data-05 is out of the pool for a recovery. Not syncing" <<<"$out" && pass "says so, and how to give it back" || fail "recovery: $out"
check "recovery: no stamp" test ! -e "$WORK/done"
rm -f "$HS_RECOVER_DIR/data-05"

echo "-- under a parent's bulk_lock_wait"
# the marks above are gone: only the pause or the marker of the parent stands between the sync and snapraid. Git Bash has no flock and no /proc/*/fdinfo.
if command -v flock >/dev/null 2>&1 && [ -r /proc/self/fdinfo/1 ]; then
  nested_() { rc=0; out=$(timeout 30 bash -c '. "$1/lib/bulklock.sh"; bulk_lock_wait 5 && bash "$1/bulk-sync.sh" --no-mover --force' _ "$SCRIPTS" 2>&1 </dev/null) || rc=$?; }
  : > "$HS_BULK_PAUSE"
  nested_
  check_eq "paused under the parent's lock: exit 0" 0 "$rc"
  grep -q "Paused by the health check" <<<"$out" && pass "the pause holds under the parent's lock too" || fail "paused: $out"
  check "paused: no stamp" test ! -e "$WORK/done"
  rm -f "$HS_BULK_PAUSE"; : > "$HS_LOCK_ADMIN"
  nested_
  grep -q "A pool change (hs pool bulk) is running" <<<"$out" && fail "the sync met its parent's lock: $out" || pass "it gets past the lock of its parent"
  check "no stamp from a sync that did not finish" test ! -e "$WORK/done"
  rm -f "$HS_LOCK_ADMIN"
else skip "no flock or /proc fdinfo: a parent's lock cannot be tested here"; fi

echo "-- the list of members: the sync reads the same one as the check of adopt --spare, and refuses on a parity line too"
if command -v flock >/dev/null 2>&1; then
  echo bulk-parity-2 > "$HS_SNAPRAID_MEMBERS"
  sync_
  check_eq "a parity member that is not mounted: exit 1" 1 "$rc"
  grep -q "parity-2 is not mounted" <<<"$out" && pass "the sync names it" || fail "members: $out"
  rm -f "$HS_SNAPRAID_MEMBERS"
else skip "no flock: the sync does not reach its list of members here"; fi

echo "-- after removed disks: what the mount script leaves running does not keep the lock"
# The real bulk-sync.sh from a copy of scripts/ in which bulk-mount.sh is a stand-in that leaves a long-lived process behind, as mergerfs does.
if command -v flock >/dev/null 2>&1 && [ -r /proc/self/fdinfo/1 ]; then
  mkdir -p "$WORK/tree" "$WORK/bin" "$WORK/bulk"; cp -a "$SCRIPTS" "$WORK/tree/scripts"
  printf '#!/usr/bin/env bash\nsleep 60 </dev/null >/dev/null 2>&1 &\necho $! > "%s"\n' "$WORK/daemon" > "$WORK/tree/scripts/bulk-mount.sh"
  printf '#!/bin/sh\ncase "$*" in *" sync"*) echo "Everything OK" ;; esac\nexit 0\n' > "$WORK/bin/snapraid"
  printf '#!/bin/sh\nexit 0\n' > "$WORK/bin/mountpoint"   # the members file of the host must not matter
  chmod +x "$WORK/bin/snapraid" "$WORK/bin/mountpoint"
  for how in "on its own" "under a parent's lock"; do
    rm -f "$WORK/daemon" "$WORK/done"; echo data-09 > "$WORK/removals"
    run='bash "$1/bulk-sync.sh" --no-mover --force'
    [ "$how" = "on its own" ] || run=". \"\$1/lib/bulklock.sh\"; bulk_lock_wait 5 && $run"
    rc=0; out=$(PATH=$WORK/bin:$PATH HS_REMOVALS_FILE=$WORK/removals HS_SYNC_REFUSED=$WORK/refused HS_PARITY_SKIP=$WORK/pskip HS_PARITY_LIMITS=$WORK/plimits HS_BULK=$WORK/bulk \
      timeout 30 bash -c "$run" _ "$WORK/tree/scripts" 2>&1 </dev/null) || rc=$?
    check_eq "$how: the sync succeeds" 0 "$rc"
    d=$(cat "$WORK/daemon" 2>/dev/null)
    if [ -n "$d" ] && kill -0 "$d" 2>/dev/null; then
      pass "$how: the mount script ran and its process still runs"
      holds=no
      for fd in "/proc/$d/fd"/*; do [ ! "$fd" -ef "$HS_LOCK" ] || holds=yes; done
      check_eq "$how: that process has no descriptor of the lock" no "$holds"
      check "$how: the lock is free after the sync" flock -n "$HS_LOCK" true
      kill "$d" 2>/dev/null || true
    else fail "$how: the mount script left no process: $(tail -n 3 <<<"$out")"; fi
  done
else skip "no flock or /proc: the descriptor of the lock cannot be tested here"; fi

echo "-- hs sys disk marks"
echo 1700000000 > "$HS_DETACHED_DIR/data-04"; : > "$HS_RECOVER_DIR/data-05"; touch -d @1700000100 "$HS_RECOVER_DIR/data-05"
out=$(bash "$SCRIPTS/disk-detach.sh" marks)
grep -q "^data-04${T}detached${T}1700000000$" <<<"$out" && grep -q "^data-05${T}recovering${T}1700000100$" <<<"$out" && pass "both kinds, with the time" || fail "marks: $out"
rm -f "$HS_DETACHED_DIR/data-04" "$HS_RECOVER_DIR/data-05"
out=$(bash "$SCRIPTS/disk-detach.sh" marks); [ -z "$out" ] && pass "nothing out: an empty list" || fail "empty: $out"
grep -q '^sys	sys disk marks	disk-detach.sh' "$SCRIPTS/lib/registry.tsv" && grep -q '("disk", "marks")' "$SCRIPTS/web-serve.py" && pass "registry row and read allowlist" || fail "wiring"

echo "-- the health check: a recovery nobody finished"
export HS_HEALTH_STATE=$WORK/h.state
: > "$HS_RECOVER_DIR/data-05"; touch -d "5 days ago" "$HS_RECOVER_DIR/data-05"
out=$(bash "$SCRIPTS/health-check.sh" --dry-run 2>&1 || true)
grep -q "data-05 has been out of the pool for 5 days for a recovery" <<<"$out" && pass "5 days is reported" || fail "5 days: $(head -c 300 <<<"$out")"
touch "$HS_RECOVER_DIR/data-05"
out=$(bash "$SCRIPTS/health-check.sh" --dry-run 2>&1 || true)
grep -q "for a recovery" <<<"$out" && fail "a fresh recovery is no problem" || pass "a fresh recovery is fine"

finish

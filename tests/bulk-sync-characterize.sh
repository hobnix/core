#!/usr/bin/env bash
# Characterization of scripts/bulk-sync.sh before it is ported (#1727, step P7 of #1444): what it does TODAY, not what it should do.
# Adds to bulk-sync-limits.sh (per-share limit, skip folders, --force), bulk-sync-skip.sh (detached, recovery, parent's lock) and
# bulk-sync-uuid.sh (Case B): the order of the checks (lock, then member not mounted), the pause, the default limit (100 files / 1 %,
# the higher of the two), the zero-size retry, `sync -E` for removed disks, the cache mover. Odd behaviour is recorded as it is; each
# case that records one says "(today)". No root: a fake snapraid and mountpoint, a copy of scripts/ with stand-ins for bulk-mount.sh and cache-mover.sh.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en HS_CALLER=ui HS_SPIN_PLAIN=1
unset HS_GUIDED_TTY HS_IGNORE_PAUSE HS_BULK_LOCKED HS_BULK_HELD
T=$'\t'
export HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings HS_LOCK=$WORK/lock HS_LOCK_ADMIN=$WORK/admin HS_BULK_PAUSE=$WORK/paused
export HS_DETACHED_DIR=$WORK/state/detached HS_RECOVER_DIR=$WORK/state/recovering
export HS_PARITY_SKIP=$WORK/parity-skip HS_PARITY_LIMITS=$WORK/parity-limits HS_SYNC_REFUSED=$WORK/sync-refused
export HS_SNAPRAID_MEMBERS=$WORK/members HS_REMOVALS_FILE=$WORK/removals HS_SYNC_DONE=$WORK/done
export HS_BULK=$WORK/bulk HS_DISKS_ROOT=$WORK/disks
mkdir -p "$HS_DETACHED_DIR" "$HS_RECOVER_DIR" "$HS_SETTINGS_DIR" "$HS_BULK/shares/docs" "$HS_BULK/shares/media" "$WORK/bin" "$WORK/disks/data-01"
echo snapraid > "$WORK/bulk-type"; echo "parity /nonexistent/snapraid.parity" > "$WORK/snapraid.conf"
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SNAPRAID_CONF=$WORK/snapraid.conf
export FAKE_DIFF=$WORK/diff FAKE_CALLS=$WORK/calls FAKE_SYNC_OUT=$WORK/syncout FAKE_MOUNTED=$WORK/mounted
: > "$FAKE_DIFF"
# fake snapraid: logs every call. sync prints $FAKE_SYNC_OUT and fails, unless its arguments contain $FAKE_OK_ON (then "Everything OK")
cat > "$WORK/bin/snapraid" <<'FAKE'
#!/usr/bin/env bash
echo "snapraid $*" >> "$FAKE_CALLS"
case " $* " in
  *" diff "*) cat "$FAKE_DIFF"; exit 2 ;;
  *" sync "*)
    if [ -n "${FAKE_OK_ON:-}" ] && [[ " $* " == *" $FAKE_OK_ON "* ]]; then echo "Everything OK"; exit 0; fi
    if [ -s "$FAKE_SYNC_OUT" ]; then cat "$FAKE_SYNC_OUT"; exit 2; fi
    echo "Everything OK"; exit 0 ;;
esac
exit 0
FAKE
# fake mountpoint: a path is mounted when it is listed in $FAKE_MOUNTED
cat > "$WORK/bin/mountpoint" <<'FAKE'
#!/usr/bin/env bash
grep -qxF "${2:-$1}" "$FAKE_MOUNTED" 2>/dev/null
FAKE
chmod +x "$WORK/bin/snapraid" "$WORK/bin/mountpoint"
command -v flock >/dev/null 2>&1 || { printf '#!/bin/sh\nexit 0\n' > "$WORK/bin/flock"; chmod +x "$WORK/bin/flock"; }
export PATH=$WORK/bin:$PATH
# a copy of scripts/ whose bulk-mount.sh and cache-mover.sh only record that they were called
mkdir -p "$WORK/tree"; cp -a "$SCRIPTS" "$WORK/tree/scripts"
printf '#!/usr/bin/env bash\necho "bulk-mount $*" >> "$FAKE_CALLS"\n' > "$WORK/tree/scripts/bulk-mount.sh"
printf '#!/usr/bin/env bash\necho "cache-mover from_sync=${HS_FROM_SYNC:-} locked=${HS_BULK_LOCKED:-}" >> "$FAKE_CALLS"\n[ -z "${FAKE_MOVER_FAIL:-}" ]\n' > "$WORK/tree/scripts/cache-mover.sh"
TREE=$WORK/tree/scripts

reset() { : > "$FAKE_CALLS"; : > "$FAKE_DIFF"; : > "$FAKE_SYNC_OUT"; : > "$FAKE_MOUNTED"; rm -f "$HS_SNAPRAID_MEMBERS" "$HS_REMOVALS_FILE" "$HS_SYNC_DONE" "$HS_BULK_PAUSE" "$HS_LOCK_ADMIN" "$HS_SYNC_REFUSED" "$HS_PARITY_LIMITS" "$HS_PARITY_SKIP"; unset FAKE_OK_ON FAKE_MOVER_FAIL; }
sync_() { rc=0; out=$(timeout 60 bash "${SYNC:-$SCRIPTS/bulk-sync.sh}" "$@" 2>&1 </dev/null) || rc=$?; }
ran() { grep -q "^snapraid .* sync" "$FAKE_CALLS"; }
nsync() { grep -c "^snapraid .* sync" "$FAKE_CALLS" || true; }
mkdiff() {   # mkdiff <path-prefix> <count> ...: SnapRAID diff with that many removed files per prefix
  local total=0 spec n i
  : > "$FAKE_DIFF"
  while [ $# -gt 0 ]; do
    spec=$1 n=$2; shift 2
    for ((i = 1; i <= n; i++)); do echo "remove $spec/file$i.bin"; done >> "$FAKE_DIFF"
    total=$((total + n))
  done
  printf '\n5000 equal\n0 added\n%d removed\n0 updated\n' "$total" >> "$FAKE_DIFF"
}

echo "-- no parity layout, no parity disk"
reset
echo zfs > "$WORK/bulk-type"
sync_
check_eq "zfs: exit 0" 0 "$rc"
grep -q "uses ZFS for /bulk: parity is always current, nothing to sync" <<<"$out" && pass "says there is nothing to sync" || fail "zfs: $out"
echo snapraid > "$WORK/bulk-type"
echo "no parity here" > "$WORK/snapraid.conf"
sync_
check_eq "no 'parity' line in the conf: exit 1" 1 "$rc"
grep -q "No parity disk yet" <<<"$out" && pass "names the step" || fail "no parity: $out"
check_eq "snapraid is not called" 0 "$(wc -l < "$FAKE_CALLS" | tr -d ' ')"
echo "parity /nonexistent/snapraid.parity" > "$WORK/snapraid.conf"

echo "-- a usage error"
sync_ --bogus
check_eq "unknown flag: exit 1" 1 "$rc"
grep -q "usage: hs pool bulk sync" <<<"$out" && pass "prints the usage" || fail "usage: $out"

echo "-- member not mounted"
reset
printf 'bulk-data-01\nbulk-data-02\n' > "$HS_SNAPRAID_MEMBERS"
printf '%s\n' "$WORK/disks/data-01" > "$FAKE_MOUNTED"
sync_
check_eq "data-02 is not mounted: exit 1" 1 "$rc"
grep -q "data-02 is not mounted (disk failed or missing). Not syncing." <<<"$out" && pass "names the member without the bulk- prefix" || fail "unmounted: $out"
grep -q "Replace it with: hs pool bulk replace" <<<"$out" && pass "names the cure" || fail "no hint: $out"
grep -q "data-01 is not mounted" <<<"$out" && fail "the mounted data-01 is named" || pass "a mounted member is not named"
check_eq "snapraid is not called" 0 "$(wc -l < "$FAKE_CALLS" | tr -d ' ')"
check "no stamp" test ! -e "$HS_SYNC_DONE"
printf '%s\n%s\n' "$WORK/disks/data-01" "$WORK/disks/data-02" > "$FAKE_MOUNTED"
sync_
check_eq "all members mounted: syncs" 0 "$rc"
ran && pass "snapraid sync ran" || fail "no sync: $out"
check_eq "stamp written by a sync that finished" synced "$(cat "$HS_SYNC_DONE" 2>/dev/null)"
reset
printf '\nbulk-data-01\n\n' > "$HS_SNAPRAID_MEMBERS"
sync_
check_eq "blank lines in the list are ignored, data-01 missing: exit 1" 1 "$rc"
reset
sync_
check_eq "no members file at all: no member check, syncs (today)" 0 "$rc"

echo "-- the lock comes before the member check"
if command -v flock >/dev/null 2>&1; then
  reset
  printf 'bulk-data-02\n' > "$HS_SNAPRAID_MEMBERS"
  : > "$HS_LOCK_ADMIN"
  flock "$HS_LOCK" sleep 20 & holder=$!
  sleep 0.5
  sync_
  check_eq "pool change running, member missing: exit 0, not 1" 0 "$rc"
  grep -q "A pool change (hs pool bulk) is running: nothing is synced this time." <<<"$out" && pass "says the pool change is running" || fail "lock: $out"
  grep -q "not mounted" <<<"$out" && fail "the member check ran before the lock: $out" || pass "the member check was not reached"
  check_eq "snapraid is not called" 0 "$(wc -l < "$FAKE_CALLS" | tr -d ' ')"
  check "no stamp" test ! -e "$HS_SYNC_DONE"
  rm -f "$HS_LOCK_ADMIN"
  rc=0; out=$(timeout 3 bash "$SCRIPTS/bulk-sync.sh" 2>&1 </dev/null) || rc=$?
  check_eq "another job holds the lock (no pool change): the sync waits (timeout 124; it waits 1800 s today)" 124 "$rc"
  grep -q "not mounted" <<<"$out" && fail "member check ran while the lock was held" || pass "still no member check while it waits"
  kill "$holder" 2>/dev/null; wait "$holder" 2>/dev/null || true
  sync_
  check_eq "lock free again: now the member check stops it" 1 "$rc"
  grep -q "data-02 is not mounted" <<<"$out" && pass "member check after the lock" || fail "after lock: $out"
else skip "no flock: the lock cannot be tested here"; fi

echo "-- the pause file"
reset
: > "$HS_BULK_PAUSE"
printf 'bulk-data-02\n' > "$HS_SNAPRAID_MEMBERS"
sync_
check_eq "paused: exit 0" 0 "$rc"
grep -q "Paused by the health check because of a failing disk or pool (see: hs health)" <<<"$out" && pass "says why, and how to lift it" || fail "pause: $out"
grep -q "hs health resume" <<<"$out" && pass "names hs health resume" || fail "no resume hint: $out"
grep -q "not mounted" <<<"$out" && fail "the member check ran during the pause" || pass "the pause comes before the member check"
check_eq "snapraid is not called" 0 "$(wc -l < "$FAKE_CALLS" | tr -d ' ')"
check "no stamp" test ! -e "$HS_SYNC_DONE"
HS_IGNORE_PAUSE=1 sync_
check_eq "HS_IGNORE_PAUSE=1 runs anyway: reaches the member check" 1 "$rc"
grep -q "data-02 is not mounted" <<<"$out" && pass "the pause is ignored" || fail "ignore pause: $out"
rm -f "$HS_SNAPRAID_MEMBERS"
HS_IGNORE_PAUSE=1 sync_
check_eq "HS_IGNORE_PAUSE=1 and nothing in the way: syncs" 0 "$rc"
ran && pass "ran" || fail "no sync"
if command -v flock >/dev/null 2>&1; then
  : > "$HS_LOCK_ADMIN"; flock "$HS_LOCK" sleep 20 & holder=$!; sleep 0.5
  sync_
  grep -q "Paused by the health check" <<<"$out" && pass "pause and pool change together: the pause answers (it is checked first)" || fail "pause+lock: $out"
  kill "$holder" 2>/dev/null; wait "$holder" 2>/dev/null || true
fi
rm -f "$HS_BULK_PAUSE" "$HS_LOCK_ADMIN"

echo "-- the default limit: 100 files or 1 % of the share, whichever is higher"
reset
mkdiff shares/docs 100
sync_
check_eq "100 removed, a small share: syncs (the limit is 'more than 100')" 0 "$rc"
reset
mkdiff shares/docs 101
sync_
check_eq "101 removed: stops" 1 "$rc"
ran && fail "synced over the limit" || pass "no sync"
check_eq "refused file: share, folder, removed, limit, total" "shares/docs${T}-${T}101${T}100${T}101" "$(cat "$HS_SYNC_REFUSED" 2>/dev/null)"
grep -q "101 files were removed since the last sync, in 1 share(s) over their limit." <<<"$out" && pass "the warning counts the files and shares" || fail "warn: $out"
grep -q "snapraid -c .* fix -m" <<<"$out" && grep -q "hs pool bulk sync --force" <<<"$out" && grep -q "parity skip <folder>, or hs share <share> parity limit <N>" <<<"$out" && pass "three notes: restore, --force, skip/limit" || fail "notes: $out"
check "no stamp when refused" test ! -e "$HS_SYNC_DONE"
# 20000 files: 1 % = 200 (+ the removed ones are counted: (files + removed) * 1 / 100)
mkdir -p "$HS_BULK/shares/big"; ( cd "$HS_BULK/shares/big" && seq 1 20000 | xargs touch )
reset
mkdiff shares/big 201
sync_
check_eq "201 removed of 20000 left: limit (20000+201)*1% = 202, syncs" 0 "$rc"
reset
mkdiff shares/big 203
sync_
check_eq "203 removed: limit (20000+203)*1% = 202, stops" 1 "$rc"
check_eq "the limit column shows the percentage" "shares/big${T}-${T}203${T}202${T}203" "$(cat "$HS_SYNC_REFUSED" 2>/dev/null)"
echo "-- the limit is per share; the folders of a share add up"
reset
mkdiff shares/docs/a 60 shares/docs/b 60 shares/media/c 99
sync_
check_eq "docs 60+60 > 100, media 99 not: stops" 1 "$rc"
grep -q "in 1 share(s) over their limit" <<<"$out" && pass "only docs is over" || fail "count: $out"
check_eq "the refused file has both folders of docs, none of media" "2:0" "$(grep -c '^shares/docs' "$HS_SYNC_REFUSED"):$(grep -c '^shares/media' "$HS_SYNC_REFUSED")"
grep -q "^shares/docs${T}a${T}60${T}100${T}120$" "$HS_SYNC_REFUSED" && pass "folder row: its own count, the limit, the share total" || fail "rows: $(cat "$HS_SYNC_REFUSED")"
reset
mkdiff shares/docs 101 shares/media 101
sync_
grep -q "in 2 share(s) over their limit" <<<"$out" && pass "two shares over: both counted" || fail "two: $out"
echo "-- only the 8 biggest folders of a share are listed (the limit still counts all)"
reset
args=(); for i in $(seq 1 10); do args+=("shares/docs/f$i" 11); done
mkdiff "${args[@]}"
sync_
check_eq "110 removed in 10 folders: stops" 1 "$rc"
check_eq "8 rows in the refused file" 8 "$(grep -c . "$HS_SYNC_REFUSED")"
check_eq "every row carries the share total 110" 8 "$(grep -c "${T}110$" "$HS_SYNC_REFUSED")"
echo "-- sensitive/ is a share like shares/"
reset
mkdiff sensitive/vault/x 101
sync_
check_eq "sensitive/vault over its limit: stops" 1 "$rc"
check_eq "row" "sensitive/vault${T}x${T}101${T}100${T}101" "$(cat "$HS_SYNC_REFUSED" 2>/dev/null)"
echo "-- removals the lines do not explain count as one anonymous share (today: share '-', folder '-')"
reset
printf '\n5000 equal\n0 added\n500 removed\n' > "$FAKE_DIFF"
sync_
check_eq "summary only: stops" 1 "$rc"
check_eq "row" "-${T}-${T}500${T}100${T}500" "$(cat "$HS_SYNC_REFUSED" 2>/dev/null)"
reset
{ for i in $(seq 1 30); do echo "remove shares/docs/f$i"; done; printf '\n5000 equal\n0 added\n130 removed\n'; } > "$FAKE_DIFF"
sync_
check_eq "30 lines and a summary of 130: the 100 unexplained ones stand alone, 100 is not over 100, syncs" 0 "$rc"
echo "-- today: the warning counts the removed files of skipped folders too, the table and the limit do not"
reset
printf 'shares/docs\tskipped\n' > "$HS_PARITY_SKIP"
mkdiff shares/docs/skipped 500 shares/media/m 101
sync_
check_eq "stops for media" 1 "$rc"
grep -q "601 files were removed since the last sync, in 1 share(s) over their limit." <<<"$out" && pass "the warning says 601 (500 of them in a skipped folder)" || fail "count: $out"
check_eq "the refused file has media only, total 101" "shares/media${T}m${T}101${T}100${T}101" "$(cat "$HS_SYNC_REFUSED" 2>/dev/null)"

echo "-- the zero-size check"
reset
mkdiff shares/docs 1
echo "The file '/mnt/x/shares/docs/seafile.log' has unexpected zero size!" > "$FAKE_SYNC_OUT"
export FAKE_OK_ON=--force-zero
sync_
check_eq "an emptied .log file: syncs again with --force-zero, exit 0" 0 "$rc"
check_eq "two sync calls" 2 "$(nsync)"
grep -q "sync --force-zero" "$FAKE_CALLS" && pass "second call has --force-zero" || fail "calls: $(cat "$FAKE_CALLS")"
grep -q "Files that are empty now but had content at the last sync (/mnt/x/shares/docs/seafile.log). Syncing again with --force-zero." <<<"$out" && pass "says which file" || fail "note: $out"
for ext in lock pid tmp; do
  reset; mkdiff shares/docs 1; export FAKE_OK_ON=--force-zero
  echo "The file '/mnt/x/a.$ext' has unexpected zero size!" > "$FAKE_SYNC_OUT"
  sync_; check_eq ".$ext is forced like .log" 0 "$rc"
done
reset; mkdiff shares/docs 1; export FAKE_OK_ON=--force-zero
echo "The file '/mnt/x/shares/docs/thesis.docx' has unexpected zero size!" > "$FAKE_SYNC_OUT"
sync_
check_eq "an emptied other file: stops, exit 1" 1 "$rc"
check_eq "one sync call only" 1 "$(nsync)"
grep -q "Empty files that had content at the last sync (a kernel crash can do that):" <<<"$out" && grep -q "  /mnt/x/shares/docs/thesis.docx" <<<"$out" && pass "lists the file" || fail "list: $out"
grep -q "Restore them: snapraid -c .* fix -f <path>. If they are meant to be empty: hs pool bulk sync --force" <<<"$out" && pass "names restore and --force" || fail "restore: $out"
grep -q "The sync did not finish (see above)." <<<"$out" && pass "ends with the failure" || fail "end: $out"
check "no stamp" test ! -e "$HS_SYNC_DONE"
reset; mkdiff shares/docs 1; export FAKE_OK_ON=--force-zero
printf "The file '/mnt/x/a.log' has unexpected zero size!\nThe file '/mnt/x/b.db' has unexpected zero size!\n" > "$FAKE_SYNC_OUT"
sync_
check_eq "a .log and a .db together: the .db decides, stops" 1 "$rc"
reset; mkdiff shares/docs 1; export FAKE_OK_ON=--force-zero
echo "The file '/mnt/x/shares/docs/thesis.docx' has unexpected zero size!" > "$FAKE_SYNC_OUT"
sync_ --force
check_eq "--force: any name is forced, exit 0" 0 "$rc"
grep -q "sync --force-zero" "$FAKE_CALLS" && pass "second call has --force-zero" || fail "calls: $(cat "$FAKE_CALLS")"
reset; mkdiff shares/docs 1
echo "something else went wrong" > "$FAKE_SYNC_OUT"
sync_
check_eq "another failure: no retry, exit 1" 1 "$rc"
check_eq "one sync call" 1 "$(nsync)"

echo "-- sync -E for a disk taken out (hs pool bulk remove)"
export SYNC=$TREE/bulk-sync.sh
reset
mkdir -p "$WORK/disks/data-09"
echo data-09 > "$HS_REMOVALS_FILE"
mkdiff shares/docs 5000
sync_
check_eq "5000 removed, a removal is pending: syncs (the limit is off, today)" 0 "$rc"
grep -q "sync -E" "$FAKE_CALLS" && pass "snapraid sync -E" || fail "calls: $(cat "$FAKE_CALLS")"
grep -q "Dropping the removed disk(s) from the parity: data-09 (files that moved count as removed here)" <<<"$out" && pass "says which disk" || fail "note: $out"
ran && pass "ran" || fail "no sync"
check "the removals file is gone after the sync" test ! -e "$HS_REMOVALS_FILE"
grep -q "^bulk-mount" "$FAKE_CALLS" && pass "bulk-mount.sh is called to write the config without the disk" || fail "no bulk-mount call"
check_eq "stamp" synced "$(cat "$HS_SYNC_DONE" 2>/dev/null)"
reset
printf 'data-09\n\ndata-10\n' > "$HS_REMOVALS_FILE"
sync_
grep -q "removed disk(s) from the parity: data-09 data-10 " <<<"$out" && pass "several disks, one per line, blank lines ignored" || fail "several: $out"
reset
: > "$HS_REMOVALS_FILE"
mkdiff shares/docs 101
sync_
check_eq "an empty removals file is no removal: the limit applies, exit 1" 1 "$rc"
reset
echo data-09 > "$HS_REMOVALS_FILE"
echo "something else went wrong" > "$FAKE_SYNC_OUT"
sync_
check_eq "a sync that fails keeps the removal: exit 1" 1 "$rc"
check "removals file is still there" test -e "$HS_REMOVALS_FILE"
grep -q "^bulk-mount" "$FAKE_CALLS" && fail "bulk-mount.sh called after a failed sync" || pass "bulk-mount.sh not called"
echo "-- sync -E and a changed UUID: forced by itself (without --force-uuid)"
reset
echo data-09 > "$HS_REMOVALS_FILE"
echo "Too many disks have changed UUIDs since the last 'sync'." > "$FAKE_SYNC_OUT"; export FAKE_OK_ON=--force-uuid
sync_
check_eq "exit 0" 0 "$rc"
grep -q "Disks were reformatted on purpose (data-09): their UUIDs changed. Syncing again with --force-uuid." <<<"$out" && pass "says so" || fail "uuid: $out"
grep -q "sync --force-uuid -E" "$FAKE_CALLS" && pass "second call: sync --force-uuid -E" || fail "calls: $(cat "$FAKE_CALLS")"
echo "-- sync -E and a zero-size file: --force is set by the removal, so any name is forced (today)"
reset
echo data-09 > "$HS_REMOVALS_FILE"
echo "The file '/mnt/x/thesis.docx' has unexpected zero size!" > "$FAKE_SYNC_OUT"; export FAKE_OK_ON=--force-zero
sync_
check_eq "exit 0" 0 "$rc"
echo "-- the member check comes before -E"
reset
echo data-09 > "$HS_REMOVALS_FILE"; printf 'bulk-data-02\n' > "$HS_SNAPRAID_MEMBERS"
sync_
check_eq "member missing: exit 1" 1 "$rc"
check "removals file untouched" test -e "$HS_REMOVALS_FILE"
check_eq "nothing was called" 0 "$(wc -l < "$FAKE_CALLS" | tr -d ' ')"

echo "-- the cache mover"
reset
sync_ --no-mover
grep -q "^cache-mover" "$FAKE_CALLS" && fail "--no-mover ran the mover" || pass "--no-mover: the mover is not called"
reset
sync_
grep -q "^cache-mover from_sync=1 locked=1$" "$FAKE_CALLS" && pass "the mover runs first, with HS_FROM_SYNC=1 under the lock of the sync" || fail "calls: $(cat "$FAKE_CALLS")"
reset; export FAKE_MOVER_FAIL=1
sync_
check_eq "a failing mover does not stop the sync: exit 0" 0 "$rc"
grep -q "The cache mover reported a problem (see above), syncing anyway." <<<"$out" && pass "warns" || fail "mover: $out"
ran && pass "synced anyway" || fail "no sync"
first=$(grep -n '^cache-mover' "$FAKE_CALLS" | head -1 | cut -d: -f1); second=$(grep -n '^snapraid .* diff' "$FAKE_CALLS" | head -1 | cut -d: -f1)
[ "${first:-9}" -lt "${second:-0}" ] && pass "the mover is before the diff" || fail "order: $(cat "$FAKE_CALLS")"
unset SYNC

finish

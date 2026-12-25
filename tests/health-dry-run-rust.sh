#!/usr/bin/env bash
# `hobnix health --dry-run` (hobnix_core::health::dry_run, then the notify dry run) and `scripts/health-check.sh --dry-run` side by side, over the
# same state: the whole output, byte for byte, and what the run leaves behind (the file of the times, the events, the numbers for Prometheus,
# the state of the last message, which a dry run never writes). The "Guided steps" line of a storage incident is not compared here: no problem of
# this test has such a key (the key rule has unit tests).
# Not compared: the number of bytes in the cache (df of a disk that other programs write to between the two runs; the test checks that both sides
# write a line of digits), a problem text with a tab or a line break in it, and text that is not UTF-8.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL HS_NOTIFY_SECOND_MIN
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test HS_NOTIFY_NO_SUDO=1   # 2027-01-15 08:00:00 UTC
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks HS_EXPIRY_TODAY=2027-01-15
export HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=$WORK/none HS_CAPABILITIES_TSV_OVERLAY=$WORK/none HS_SCRIPTS=$SCRIPTS
# the events: a fake python that writes the arguments after `state-db.py emit` (the environment of the scripts is a list, so no variable names
# the side: the file is moved after each run)
export HS_EVENT_NOROOT=1 HS_PYTHON=$WORK/fake-python
printf '#!/usr/bin/env bash\n[ "${2:-}" = emit ] || exit 0\nshift 2\necho "$*" >> "%s/events.log"\n' "$WORK" > "$WORK/fake-python"
chmod +x "$WORK/fake-python"
NOW=$HS_NOW
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp" "$WORK/rs" "$WORK/sh"
: > "$HS_CAPABILITIES_FILE"

# each side has its own acknowledgements, file of the times and folder of the channels
use() {   # use <rs|sh>
  export HS_SIDE=$1 HS_ACK_FILE=$WORK/$1/ack HS_SINCE_FILE=$WORK/$1/since HS_NOTIFY_CHANNELS_DIR=$WORK/$1/channels
  export HS_METRICS_DIR=$WORK/$1/metrics HS_SNAPRAID_CONTENT=$WORK/$1/snapraid.content HS_CACHE_MOUNT=$WORK/cache
  mkdir -p "$HS_NOTIFY_CHANNELS_DIR" "$HS_METRICS_DIR"
}
reset() { for d in rs sh; do rm -rf "${WORK:?}/$d"; mkdir -p "$WORK/$d/channels"; done; }
put() {   # put <ack|since|told> <printf text>: the same state on both sides
  local d f
  for d in rs sh; do
    case "$1" in told) f=$WORK/$d/channels/.told ;; *) f=$WORK/$d/$1 ;; esac
    printf '%b' "$2" > "$f"
  done
}
problems() {   # the same four problems for each case: three of expiry and a locked storage
  printf 'soon\t2027-02-10\t\ndue\t2027-01-18\t\nold\t2026-12-01\tpay\n' > "$HS_STATE_DIR/expiry"
  : > "$HS_RUN_DIR/storage-locked"
}
files() {
  local d=$1 f
  for f in "$WORK/$d/since" "$WORK/$d/metrics/hs.prom" "$WORK/$d/metrics/hs.prom.tmp" "$HS_HEALTH_STATE"; do
    if [ -e "$f" ]; then echo "== $(basename "$f")"; sed -E 's/^(hs_cache_waiting_bytes) [0-9]+$/\1 N/' "$f"; else echo "== $(basename "$f") missing"; fi
  done
  echo "== events"; sort "$WORK/events.$d" 2>/dev/null || true
}
run_sides() {
  rm -f "$WORK/events.log" "$WORK/events.rs" "$WORK/events.sh"
  use rs; "$bin" health --dry-run </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err" || true
  mv "$WORK/events.log" "$WORK/events.rs" 2>/dev/null || true
  use sh; bash "$SCRIPTS/health-check.sh" --dry-run </dev/null >"$WORK/sh.out" 2>/dev/null || true
  mv "$WORK/events.log" "$WORK/events.sh" 2>/dev/null || true
}
same() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same output: $1"
  else fail "output differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 1500) | rs $(cat -A "$WORK/rs.out" | head -c 1500) $(head -c 300 "$WORK/rs.err")"; fi
  if [ "$(files rs | sed "s#$WORK/rs#X#g")" = "$(files sh | sed "s#$WORK/sh#X#g")" ]; then pass "same files and events: $1"
  else fail "files differ: $1: sh $(files sh | head -c 800) | rs $(files rs | head -c 800)"; fi
}
dry() { run_sides; same "$1"; }
state() {   # state <last message time> <keys...>: health.state of the last message
  local t=$1; shift
  { echo "$t"; printf '%s\n' "$@"; } > "$HS_HEALTH_STATE"
}
# a fake mountpoint: yes for the folders named in the file $HS_MOUNTED (one per line, without a trailing slash; the script and the program ask with and without)
export HS_MOUNTED=$WORK/mounted
mkdir -p "$WORK/bin"
printf '#!/usr/bin/env bash\n[ "$1" = -q ] && [ -f "%s" ] && grep -qxF -- "${2%%/}" "%s"\n' "$HS_MOUNTED" "$HS_MOUNTED" > "$WORK/bin/mountpoint"
chmod +x "$WORK/bin/mountpoint"
export PATH=$WORK/bin:$PATH
mkdir -p "$WORK/cache"; printf '%s\n' "$WORK/cache" > "$HS_MOUNTED"

problems
echo "-- what is sent"
rm -f "$HS_HEALTH_STATE"; reset
dry "no state: needs attention"
state 1799999000 expiry:due:due expiry:old:expired expiry:soon:soon storage:locked
dry "the same set a moment ago: nothing to send"
state $((NOW - 90000)) expiry:due:due expiry:old:expired expiry:soon:soon storage:locked
dry "the same set a day ago: still open"
state 1799999000 expiry:due:due
dry "another set: needs attention"
printf 'nonsense\nexpiry:due:due\n' > "$HS_HEALTH_STATE"
dry "the time is no number"
echo "-- acknowledged"
state 1799999000 expiry:due:due expiry:old:expired expiry:soon:soon storage:locked
put ack 'expiry:soon:soon\t1700000000\t-\tann\n'
dry "one acknowledged, the set changed"
put ack "expiry:soon:soon\t1700000000\t-\tann\nexpiry:due:due\t1\t-\tb\nexpiry:old:expired\t1\t-\tb\nstorage:locked\t1\t-\tb\n"
dry "all acknowledged"
echo "-- no problem"
rm -f "$HS_STATE_DIR/expiry" "$HS_RUN_DIR/storage-locked"; reset
state 1799999000 expiry:due:due
dry "all clear"
rm -f "$HS_HEALTH_STATE"
dry "no problem and no state: nothing to send"
echo "-- the numbers for Prometheus"
problems; reset
touch "$WORK/rs/snapraid.content" "$WORK/sh/snapraid.content"
dry "the parity and the cache are there"
for d in rs sh; do grep -Eq '^hs_cache_waiting_bytes [0-9]+$' "$WORK/$d/metrics/hs.prom" && pass "$d: the cache line has digits" || fail "$d: the cache line has no digits"; done
grep -q hs_cache_waiting_bytes "$WORK/sh/metrics/hs.prom" && pass "the script wrote the cache line" || fail "the test never reached the cache line"
grep -q hs_snapraid_last_sync "$WORK/sh/metrics/hs.prom" && pass "the script wrote the parity line" || fail "the test never reached the parity line"
rm -f "$WORK/rs/snapraid.content" "$WORK/sh/snapraid.content"; rm -f "$HS_MOUNTED"
dry "neither is there"
finish

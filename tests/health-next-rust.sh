#!/usr/bin/env bash
# `hobnix health next` (hobnix_core::health::next_lines) and `scripts/health.sh next` side by side, over the same state: the lines are the text of each
# problem that is not acknowledged, a tab and the fix command; the contract is those lines byte for byte, and what the run leaves behind (the file of
# the times, the events). Not compared: a problem text with a tab or a line break in it, and text that is not UTF-8.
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
  mkdir -p "$HS_NOTIFY_CHANNELS_DIR"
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
  for f in "$WORK/$d/since"; do if [ -e "$f" ]; then cat "$f"; else echo missing; fi; done
  echo "== events"; sort "$WORK/events.$d" 2>/dev/null || true
}
run_sides() {
  rm -f "$WORK/events.log" "$WORK/events.rs" "$WORK/events.sh"
  use rs; "$bin" health next </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err" || true
  mv "$WORK/events.log" "$WORK/events.rs" 2>/dev/null || true
  use sh; bash "$SCRIPTS/health.sh" next </dev/null >"$WORK/sh.out" 2>/dev/null || true
  mv "$WORK/events.log" "$WORK/events.sh" 2>/dev/null || true
}
same() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same lines: $1"
  else fail "lines differ: $1: sh $(cat -A "$WORK/sh.out" | head -c 1200) | rs $(cat -A "$WORK/rs.out" | head -c 1200) $(head -c 300 "$WORK/rs.err")"; fi
  if [ "$(files rs)" = "$(files sh)" ]; then pass "same files and events: $1"
  else fail "files differ: $1"; fi
}
next() {   # next <what> <lines>
  run_sides
  same "$1"
  check_eq "$1: lines" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}
many() {   # problems whose texts reach several hints (expiry hints are free text)
  printf 'a\t2027-01-18\tbackup the vault\nb\t2027-01-18\trun hs share media perm now\nc\t2027-01-18\tsee disk list\nd\t2027-01-18\ttemp disk\ne\t2027-01-18\tpool of items\nf\t2027-01-18\tfree space\n' > "$HS_STATE_DIR/expiry"
}

problems
echo "-- the problems"
reset
next "four problems, no acknowledgement" 4
many
reset
next "texts for each hint" 7
echo "-- acknowledged"
problems
reset
put ack 'expiry:soon:soon\t1700000000\t-\tann\n'
next "one acknowledged for good" 3
reset
put ack "expiry:soon:soon\t1700000000\t$((NOW - 1))\tann\n"
next "an acknowledgement that has ended" 4
echo "-- no problem"
rm -f "$HS_STATE_DIR/expiry" "$HS_RUN_DIR/storage-locked"
reset
put since 'expiry:soon:soon\t1799000000\n'
next "no problem: nothing is written, the old times go" 0
finish

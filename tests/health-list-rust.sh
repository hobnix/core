#!/usr/bin/env bash
# The list of the problems that Rust prints (hobnix_core::health::list_lines, `hobnix health list`) and `scripts/health-check.sh --list` side by
# side, over the same state: the problems come from the expiry file and a marker of locked storage; the acknowledgements, the file of the times and
# the file of the channels told are varied. The contract is the seven columns of each line and their order, byte for byte. The script writes the
# file of the times and prunes the file of the channels at each run, so the program runs first, on state that the script has not touched yet. The
# writes themselves are compared by a later test (the program does not write them yet).
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a key that is empty in the file of the times (bash refuses the subscript);
#   - an end of an acknowledgement or a time that does not fit in 64 bits;
#   - text that is not UTF-8, and a problem text with a tab in it (the list is cut at it).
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
export HS_ACK_FILE=$WORK/ack HS_SINCE_FILE=$WORK/since HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks HS_EXPIRY_TODAY=2027-01-15
export HS_NOTIFY_CHANNELS_DIR=$WORK/channels HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=$WORK/none HS_CAPABILITIES_TSV_OVERLAY=$WORK/none
NOW=$HS_NOW
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp" "$WORK/channels"
: > "$HS_CAPABILITIES_FILE"

reset() { rm -f "$HS_ACK_FILE" "$HS_SINCE_FILE" "$WORK/channels/.told"; }
problems() {   # the same four problems for each case: three of expiry and a locked storage
  printf 'soon\t2027-02-10\t\ndue\t2027-01-18\t\nold\t2026-12-01\tpay\n' > "$HS_STATE_DIR/expiry"
  : > "$HS_RUN_DIR/storage-locked"
}
list() {   # list <what> <lines>
  "$bin" health list </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err" || true
  bash "$SCRIPTS/health-check.sh" --list </dev/null >"$WORK/sh.out" 2>/dev/null || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 1200) | rs $(cat -A "$WORK/rs.out" | head -c 1200) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: lines" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}

problems
echo "-- no state"
reset
list "no acknowledgement, no times, no channels told" 4
rm -f "$HS_STATE_DIR/expiry" "$HS_RUN_DIR/storage-locked"
reset
list "no problem" 0

echo "-- the acknowledgements"
problems
reset
printf 'expiry:soon:soon\t1700000000\t-\tann\tfor the move\n' > "$HS_ACK_FILE"
list "acknowledged for good" 4
reset
printf 'expiry:soon:soon\t1700000000\t%s\tann\t\nexpiry:due:due\t1700000000\t%s\tbob\tn\n' "$((NOW + 100))" "$((NOW - 1))" > "$HS_ACK_FILE"
list "one still running, one ended" 4
reset
printf 'expiry:soon:soon\t1700000000\t%s\t\t\n' "$NOW" > "$HS_ACK_FILE"
list "ending exactly now, no one named" 4
reset
printf 'expiry:soon:soon\t1700000000\n\texpiry:old:expired\t1\t-\twho\n\nstorage:locked\t5\tsoon\tme' > "$HS_ACK_FILE"
list "an old row with two columns, a leading tab, a last line without a newline" 4
reset
printf 'expiry:soon:soon\t1700000000\t-\ta\nexpiry:soon:soon\t1700000000\t12345\tb\n' > "$HS_ACK_FILE"
list "a key twice: the last row counts" 4

echo "-- since and the channels told"
reset
printf 'expiry:soon:soon\t1799990000\nexpiry:due:due\tnot-a-time\nstorage:locked\t7\nstale:key\t5\nexpiry:old:expired\t1790000000' > "$HS_SINCE_FILE"
list "times, one that is no number, one without a newline" 4
reset
printf 'expiry:soon:soon\t1799990000\tntfy,mail\nexpiry:due:due\t1\t\nexpiry:old:expired\t2\tmatrix\nexpiry:old:expired\t3\tmail\nstorage:locked\t5' > "$WORK/channels/.told"
list "channels told, an empty one, two rows, a short one" 5
reset
printf 'expiry:soon:soon\t1700000000\t-\tann\n' > "$HS_ACK_FILE"
printf 'expiry:soon:soon\t1799000000\n' > "$HS_SINCE_FILE"
printf 'expiry:soon:soon\t1799000000\tntfy\n' > "$WORK/channels/.told"
list "all three on one problem" 4
finish

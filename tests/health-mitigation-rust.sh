#!/usr/bin/env bash
# The problems of the marker files of the automatic mitigation, in the health check that Rust has taken over (hobnix_core::health, `hobnix health
# problems`) and scripts/health-check.sh --list side by side, over the same marker files. The script writes the markers only in a real run, never
# with --list; the test lays them out by hand. The test compares only the lines of the keys mitigation:*. The contract is the key and the text of
# each problem, in the same order, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the order of `sort -u` of the apps that could not be listed under a locale other than C (the program sorts by the bytes);
#   - a text with a tab in it (cut -f1,2 of the list cuts it) and text that is not UTF-8.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_ACK_FILE=$WORK/ack HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks
export HS_INCIDENT_PAUSED=$WORK/state/incident-paused HS_BULK_PAUSE=$WORK/bulk.paused
AREAS='^mitigation:'
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp"

reset() { rm -rf "${HS_STATE_DIR:?}" "${HS_RUN_DIR:?}" "$HS_BULK_PAUSE"; mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR"; }
mark() { printf '%b' "$2" > "$1"; }
compare() {   # compare <what> <number of problems>
  bash "$SCRIPTS/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" > "$WORK/sh.out" || true
  "$bin" health problems </dev/null 2>"$WORK/rs.err" | grep -aE "$AREAS" > "$WORK/rs.out" || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 1200) | rs $(cat -A "$WORK/rs.out" | head -c 1200) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}
F=$HS_STATE_DIR/mitigation-frozen B=$HS_STATE_DIR/mitigation-blocked K=$HS_STATE_DIR/mitigation-backup
P=$HS_INCIDENT_PAUSED U=$HS_RUN_DIR/incident-unlisted

echo "-- nothing"
reset
compare "no marker" 0

echo "-- a freeze"
mark "$F" 'pools=tank\nskipped=a\n'
compare "the mark without paused apps is a freeze that was resumed" 0
mark "$P" 'web\nnextcloud, x\n'
compare "frozen apps" 1
mark "$P" 'web'
compare "a paused list without a newline" 1
mark "$P" ''
compare "an empty paused list" 0
mark "$P" 'a\n\nb\n'
compare "an empty line in the paused list" 1
mark "$F" 'skipped=a\npools=big\npools=other\n'
compare "the first pools= line wins" 1

echo "-- what a lock kept out"
reset
mark "$B" 'pools=tank\nweb\tbackup\nmail\tscrub\n'
compare "two apps held" 1
mark "$B" 'pools=tank\nweb\tbackup\nlast\tno newline'
compare "a last line without a newline is not read" 1
mark "$B" 'pools=tank\nlast\tno newline'
compare "only a last line without a newline" 0
mark "$B" 'pools=tank\nweb\tbackup\nmail\tscrub\ndone\tmove\n'
mark "$P" 'done\n'
compare "one of them is paused by now" 1
mark "$P" 'web\nmail\ndone\n'
compare "all of them are paused by now" 0
mark "$F" 'pools=tank\n'; mark "$P" ''
compare "a resumed freeze hides the held apps" 0
rm -f "$F"
compare "no freeze mark: the held apps are told" 1
mark "$B" 'pools=tank\n\tx\nsolo\n\n'
rm -f "$P"
compare "an empty name, a name without a holder, an empty line" 1

echo "-- apps that could not be listed"
reset
mark "$U" 'zeta\nalpha\n  beta \nalpha\nlisted\n'
compare "sorted, once, trimmed" 1
mark "$P" 'listed\nbeta\n'
compare "the paused ones are left out" 1
mark "$P" 'zeta\nalpha\n  beta \nlisted\n'
compare "the name is trimmed, the line is not: beta is still told" 1
mark "$P" 'zeta\nalpha\nbeta\nlisted\n'
compare "all paused" 0
mark "$U" ''
compare "an empty list" 0

echo "-- a backup and a pause"
reset
mark "$K" 'disk:sda:smart\nmore\n'
compare "a backup was started" 1
mark "$HS_BULK_PAUSE" 'auto=1\nkeys=disk:sda:smart,zfs:tank:DEGRADED\nsince=5\n'
compare "a pause with causes" 2
mark "$HS_BULK_PAUSE" ''
compare "an empty pause file" 2
rm -f "$K"
mark "$HS_BULK_PAUSE" 'auto=1\nkeys=a\nkeys=b\n'
compare "the first keys line" 1

echo "-- all in the order of the script"
reset
mark "$F" 'pools=tank\n'; mark "$P" 'web\n'
mark "$B" 'pools=tank\nmail\tscrub\n'
mark "$U" 'x\n'; mark "$K" 'disk:sdb:bad\n'; mark "$HS_BULK_PAUSE" 'keys=disk:sdb:bad\n'
compare "five problems" 5
finish

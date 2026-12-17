#!/usr/bin/env bash
# The checks of the health check that Rust has taken over (hobnix_core::health, `hobnix health problems`) and scripts/health-check.sh --list side by
# side, area by area: the disk self-tests, disks taken out by hand, recoveries, locked storage and the backup. Both read the same state files and the
# same pretended time (HS_NOW). The script also runs the areas that are not ported; the test makes them silent where it can and compares only the
# lines of the keys of the areas under test. The contract is the key and the text of each problem, in the same order, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a state file value that is not a whole number of seconds where one is read (bash stops with an arithmetic error, the program skips the check);
#   - a key twice in backup.state or selftest.state (the script holds both lines in one text, the program takes the first);
#   - a marker file with more than one line or more than 4096 bytes, and text that is not UTF-8;
#   - the order of file names when the locale sorts differently from the bytes (the test runs with LC_ALL=C);
#   - files that cannot be read as root.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_NOW=1800000000 HS_CALLER=test
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/selftest.state
export HS_HEALTH_STATE=$WORK/h.state HS_ACK_FILE=$WORK/ack HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_SINCE_FILE=$WORK/since
NOW=$HS_NOW; DAY=86400
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp"
AREAS='^(selftest|detached|recovering|storage|backup):'

reset() { rm -rf "${HS_STATE_DIR:?}" "${HS_RUN_DIR:?}" "$HS_BACKUP_STATE" "$HS_SELFTEST_STATE" "$HS_ACK_FILE" "$HS_HEALTH_STATE"; mkdir -p "$HS_STATE_DIR/detached" "$HS_STATE_DIR/recovering" "$HS_RUN_DIR"; }
compare() {   # compare <what> <number of problems>
  bash "$SCRIPTS/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" > "$WORK/sh.out" || true
  "$bin" health problems </dev/null 2>"$WORK/rs.err" > "$WORK/rs.out"; echo "$?" > "$WORK/rs.rc"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && [ "$(cat "$WORK/rs.rc")" = 0 ]; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}

echo "-- nothing set"
reset
compare "no state files" 0

echo "-- locked storage"
touch "$HS_RUN_DIR/storage-locked"
compare "the marker is there" 1
rm -f "$HS_RUN_DIR/storage-locked"

echo "-- self-tests"
printf 'short=%s\nlong=%s\n' "$((NOW - 14 * DAY))" "$((NOW - 45 * DAY))" > "$HS_SELFTEST_STATE"
compare "exactly 14 and 45 days are fine" 0
printf 'short=%s\nlong=%s\n' "$((NOW - 14 * DAY - 1))" "$((NOW - 45 * DAY - 1))" > "$HS_SELFTEST_STATE"
compare "a second more is a problem, each with its days" 2
printf 'short=%s\n' "$((NOW - 30 * DAY))" > "$HS_SELFTEST_STATE"
compare "only the short one" 1
printf 'long=%s\nshort=\nother=1\n' "$((NOW - 60 * DAY))" > "$HS_SELFTEST_STATE"
compare "an empty value is no value" 1
printf 'short=%s' "$((NOW - 20 * DAY))" > "$HS_SELFTEST_STATE"
compare "no newline at the end" 1
rm -f "$HS_SELFTEST_STATE"

echo "-- detached disks and recoveries"
printf '%s\n' "$((NOW - 7200))" > "$HS_STATE_DIR/detached/sdb"
printf '%s\n' "$((NOW - 7201))" > "$HS_STATE_DIR/detached/sdc"
printf '%s' "$((NOW - 86400 * 3))" > "$HS_STATE_DIR/detached/sdd"
printf 'later\n' > "$HS_STATE_DIR/detached/sde"
printf '%s\n' "$((NOW - 99999))" > "$HS_STATE_DIR/detached/.hidden"
mkdir -p "$HS_STATE_DIR/detached/adir"
compare "detached: 7200 s is fine, a second more is not; text, hidden files and folders are skipped" 2
for n in rec1 rec2 rec3 rec4; do : > "$HS_STATE_DIR/recovering/$n"; done
touch -d "@$((NOW - 3 * DAY))" "$HS_STATE_DIR/recovering/rec1"
touch -d "@$((NOW - 3 * DAY - 1))" "$HS_STATE_DIR/recovering/rec2"
touch -d "@$((NOW - 10 * DAY))" "$HS_STATE_DIR/recovering/rec3"
touch -d "@$((NOW + 5 * DAY))" "$HS_STATE_DIR/recovering/rec4"
compare "recoveries: three days exactly is fine, the days are counted" 4
rm -rf "${HS_STATE_DIR:?}/detached" "${HS_STATE_DIR:?}/recovering"; mkdir -p "$HS_STATE_DIR/detached" "$HS_STATE_DIR/recovering"

echo "-- backup"
b() { printf '%b' "$1" > "$HS_BACKUP_STATE"; }
b "last_ok=$NOW\nstatus=ok\nused_pct=40\n"
compare "a fresh backup" 0
b "last_ok=$((NOW - 129600))\nstatus=ok\n"
compare "36 hours exactly is fine" 0
b "last_ok=$((NOW - 129601))\nstatus=ok\n"
compare "a second more is stale" 1
b "last_ok=$((NOW - 400000))\nstatus=failed\n"
compare "stale and failed" 2
b "status=ok\n"
compare "never finished" 1
b "status=new\n"
compare "new: not yet run, nothing to report" 0
b ""
compare "an empty state file" 1
b "last_ok=$NOW\nstatus=ok\ndrill_ok=$((NOW - 45 * DAY))\ndrill_ct_ok=$((NOW - 90 * DAY))\n"
compare "drills exactly at their limits" 0
b "last_ok=$NOW\nstatus=ok\ndrill_ok=$((NOW - 45 * DAY - 1))\ndrill_ct_ok=$((NOW - 90 * DAY - 1))\n"
compare "drills a second over" 2
b "last_ok=$NOW\nstatus=ok\nfirst_ok=$((NOW - 46 * DAY))\n"
compare "no drill yet, the first backup older than 45 days" 1
b "last_ok=$NOW\nstatus=ok\nfirst_ok=$((NOW - 46 * DAY))\ndrill_ok=$NOW\n"
compare "a drill that worked beats the first backup" 0
b "last_ok=$NOW\nstatus=ok\nfirst_ok=$((NOW - 45 * DAY))\n"
compare "the first backup exactly 45 days ago" 0
b "last_ok=$NOW\nstatus=ok\noffsite=1\n"
compare "an off-site copy that never ran" 1
b "last_ok=$NOW\nstatus=ok\noffsite=1\noffsite_ok=$((NOW - 259200))\n"
compare "an off-site copy exactly 3 days old" 0
b "last_ok=$NOW\nstatus=ok\noffsite=1\noffsite_ok=$((NOW - 259201))\n"
compare "an off-site copy a second older" 1
b "last_ok=$NOW\nstatus=ok\noffsite=0\n"
compare "off-site not asked for" 0
b "last_ok=$NOW\nstatus=ok\nused_pct=84\n"
compare "84 % full" 0
b "last_ok=$NOW\nstatus=ok\nused_pct=85\n"
compare "85 % full" 1
b "last_ok=$NOW\nstatus=ok\nused_pct=100"
compare "100 % and no newline at the end" 1
b "last_ok=$((NOW + 3600))\nstatus=ok\n"
compare "a backup in the future" 0
b "last_ok=$((NOW - 100 * DAY))\nstatus=failed\ndrill_ok=$((NOW - 50 * DAY))\ndrill_ct_ok=$((NOW - 100 * DAY))\noffsite=1\nused_pct=99\n"
compare "everything at once, in the order of the script" 6
rm -f "$HS_BACKUP_STATE"

echo "-- the order across areas"
touch "$HS_RUN_DIR/storage-locked"
b "last_ok=$((NOW - 200000))\nstatus=failed\n"
printf 'short=%s\n' "$((NOW - 20 * DAY))" > "$HS_SELFTEST_STATE"
printf '%s\n' "$((NOW - 99999))" > "$HS_STATE_DIR/detached/sdx"
compare "selftest, detached, locked, backup in one run" 5
finish

#!/usr/bin/env bash
# The disks check of the health check that Rust has taken over (hobnix_core::health, `hobnix health problems`) and scripts/health-check.sh --list side by
# side, over the same readings. The scripts it reads (monitor.sh --disks, disk-health.sh --list, state.sh problems, live.sh check, lib/pkg_slots.py
# problems) are fakes in a copy of the scripts folder that print what the test file says. The script also runs the areas that are not ported; the test
# compares only the lines of the keys of the area under test, in the same order, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the number formats of awk beyond plain digits, a fraction and an exponent (hexadecimal and "inf" read differently in mawk and gawk);
#   - values beyond 2^53 in the pending sector or temperature column;
#   - a text with a tab in it (cut -f1,2 of the list cuts it);
#   - text that is not UTF-8.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, python3 or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
need_root
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE HS_MAX_TEMP
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_ACK_FILE=$WORK/ack HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks
export HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=$WORK/none HS_CAPABILITIES_TSV_OVERLAY=$WORK/none
DATA=$WORK/data
AREAS='^(disk:|live:|pkg:|state:|x:)'
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp" "$DATA"

# the scripts folder with fakes that print $DATA/<name>
cp -R "$SCRIPTS" "$WORK/scripts"
for f in monitor state live; do
  printf '#!/usr/bin/env bash\ncat "%s/%s" 2>/dev/null\nexit "${FAKE_EXIT:-0}"\n' "$DATA" "$f" > "$WORK/scripts/$f.sh"
done
printf '#!/usr/bin/env bash\ncat "%s/verdicts" 2>/dev/null\n' "$DATA" > "$WORK/disk-health.sh"
printf '#!/usr/bin/env python3\nimport sys\nsys.stdout.write(open("%s/packages").read() if len(sys.argv) > 1 and sys.argv[1] == "problems" else "")\n' "$DATA" > "$WORK/scripts/lib/pkg_slots.py"
export HS_SCRIPTS=$WORK/scripts HS_DISK_HEALTH=$WORK/disk-health.sh

reset() { rm -f "${DATA:?}"/*; : > "$HS_CAPABILITIES_FILE"; unset HS_MAX_TEMP; }
compare() {   # compare <what> <number of problems>
  bash "$WORK/scripts/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" > "$WORK/sh.out" || true
  "$bin" health problems </dev/null 2>"$WORK/rs.err" | grep -aE "$AREAS" > "$WORK/rs.out" || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 900) | rs $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}
disk() { printf '%s\tx\tx\t%s\t%s\t%s\tx\tx\t%s\n' "$1" "$2" "$3" "$4" "$5"; }   # name model temp verdict pending

echo "-- the facts of each disk"
reset
compare "nothing printed" 0
{ disk sda "WD Red" 40 PASS 0; disk sdb "T7" 54 PASS -; } > "$DATA/monitor"
compare "healthy disks" 0
{ disk sda "WD Red" 55 FAIL 3; disk sdb "T7" 54 PASS 0; disk sdc NVMe - PASS 0; disk sdd Odd 60.9 FAIL 2.7; } > "$DATA/monitor"
compare "fail, pending and heat" 6
{ disk sda "WD Red" 1e2 PASS 1e1; disk sdb X +56 PASS -3; disk sdc Y " 57" PASS ".5"; } > "$DATA/monitor"
compare "numbers as awk reads them" 5
disk sda "Last" 70 FAIL 1 | tr -d '\n' > "$DATA/monitor"
compare "last line without a newline" 3
printf 'sda\tx\n' > "$DATA/monitor"
compare "a short line" 0
FAKE_EXIT=3 compare "the script fails after printing" 0

echo "-- verdicts, state, live state and packages"
reset
printf 'sda\t-\t-\tWD Red\tBAD\t-\t3 reallocated sectors\nsdb\t-\t-\tT7\tOK\t-\tfine\nsdc\t-\t-\tOdd\tBAD\t-\t\n' > "$DATA/verdicts"
compare "disks rated BAD (as root)" 2
printf 'sda\t-\t-\tWD\tBAD\t-\tno newline' > "$DATA/verdicts"
compare "a last line without a newline" 0
rm -f "$DATA/verdicts"
printf 'disk:abc:missing\tdisk abc is missing\n\tno key\nlonely\t\nx:two\ta\n' > "$DATA/state"
compare "rows of the state database" 2
printf 'live:collector\tthe collector is not running\n' > "$DATA/live"
compare "the live state is off without its capability" 2
echo live-state > "$HS_CAPABILITIES_FILE"
compare "the live state is on" 3
printf 'pkg:x:check\tthe check says no\n' > "$DATA/packages"
compare "package checks" 4

echo "-- the order across the parts"
reset
echo live-state > "$HS_CAPABILITIES_FILE"
disk sda "WD Red" 60 FAIL 2 > "$DATA/monitor"
printf 'sdb\t-\t-\tT7\tBAD\t-\tworn\n' > "$DATA/verdicts"
printf 'x:state\ts\n' > "$DATA/state"; printf 'live:l\tl\n' > "$DATA/live"; printf 'pkg:p\tp\n' > "$DATA/packages"
compare "all parts in the order of the script" 7
finish

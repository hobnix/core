#!/usr/bin/env bash
# The certificate check of the domain controller in the health check that Rust has taken over (hobnix_core::health, `hobnix health problems`) and
# scripts/health-check.sh --list side by side, over the same fake incus (the list of instances and what openssl prints inside the controller) and
# a pretended time (HS_NOW). The script also runs the areas that are not ported; the test compares only the lines of the keys cert:*. The contract
# is the key and the text of each problem, in the same order, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - an end date in a shape other than openssl's (`Dec  5 23:59:59 2026 GMT`): date -d takes many more, the program takes this one;
#   - an instance that does not answer within the 30 seconds (the same limit on both sides, but not worth a test that waits).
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_INCUS HS_DC HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test   # 2027-01-15 08:00:00 UTC
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_ACK_FILE=$WORK/ack HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks
AREAS='^cert:'
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp" "$WORK/bin"

cat > "$WORK/bin/incus" <<'FAKE'
#!/usr/bin/env bash
case "$1" in
  list)
    case " $* " in
      *" json "*) cat "$WORK/instances.json" ;;
      *" ns "*) cat "$WORK/instances.ns" ;;
      *) cat "$WORK/instances.n" ;;
    esac ;;
  exec) [ -f "$WORK/enddate.$2" ] && cat "$WORK/enddate.$2" ;;
esac
exit 0
FAKE
# the program clears the environment of what it starts: the fake carries the folder of the test in its text
sed -i "s#\$WORK#$WORK#g" "$WORK/bin/incus"
chmod +x "$WORK/bin/incus"
export PATH=$WORK/bin:$PATH

# controller <name> <Running|Stopped>: the instances of the server, the controller and a web instance
controller() {
  printf '[{"name":"%s","type":"container","status":"%s","expanded_devices":{}},{"name":"web","type":"container","status":"Running","expanded_devices":{}}]\n' "$1" "$2" > "$WORK/instances.json"
  printf '%s,%s\nweb,RUNNING\n' "$1" "$(tr '[:lower:]' '[:upper:]' <<<"$2")" > "$WORK/instances.ns"
  printf '%s\nweb\n' "$1" > "$WORK/instances.n"
}
ends() { printf 'notAfter=%s\n' "$2" > "$WORK/enddate.$1"; }
compare() {   # compare <what> <number of problems>
  bash "$SCRIPTS/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" > "$WORK/sh.out" || true
  "$bin" health problems </dev/null 2>"$WORK/rs.err" | grep -aE "$AREAS" > "$WORK/rs.out" || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 900) | rs $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}

echo "-- the end date"
controller dc1 Running
ends dc1 "Jun  5 12:00:00 2027 GMT"
compare "far from the end" 0
ends dc1 "Feb 14 08:00:00 2027 GMT"
compare "exactly thirty days" 0
ends dc1 "Feb 13 09:00:00 2027 GMT"
compare "twenty-nine days and an hour" 1
ends dc1 "Jan 16 07:59:59 2027 GMT"
compare "less than a day" 1
ends dc1 "Jan 15 08:00:00 2027 GMT"
compare "ends now: expired" 1
ends dc1 "Dec  5 23:59:59 2026 GMT"
compare "long over" 1
ends dc1 "Jan  5 10:00:00 2027 GMT"
compare "a day with a space in front" 1

echo "-- no date"
ends dc1 "not a date"
compare "a date that is none" 0
printf 'garbage\n' > "$WORK/enddate.dc1"
compare "no notAfter line" 0
rm -f "$WORK/enddate.dc1"
compare "openssl fails" 0

echo "-- the controller"
ends dc1 "Jan 20 08:00:00 2027 GMT"
controller dc1 Stopped
compare "the controller is stopped" 0
controller dc2 Running; ends dc2 "Jan 20 08:00:00 2027 GMT"
compare "dc2 is the controller when there is no dc1" 1
controller dc10 Running; ends dc10 "Jan 20 08:00:00 2027 GMT"
compare "the first dc<number>" 1
export HS_DC=dc9; controller dc9 Running; ends dc9 "Jan 20 08:00:00 2027 GMT"
compare "HS_DC names the controller" 1
unset HS_DC
printf '[]\n' > "$WORK/instances.json"; : > "$WORK/instances.ns"; : > "$WORK/instances.n"
compare "no instance" 0
finish

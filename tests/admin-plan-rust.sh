#!/usr/bin/env bash
# hs sys admin plan: the Rust read (rust:admin, hobnix_core::ops "admin plan") and admin-change.sh side by side, on the same files and the
# same stand-ins (the push address, bulk-type, the cache mountpoint, the hwmon folder). The contract of the row is stdout and the exit code:
# both must be the same byte for byte, the refusals with their codes included. Every shape the program does not take (another verb, an
# unknown action or option, a missing value) is handed to the script: those are compared too. `start` stays on the script; the row check
# below shows it.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, or off Linux, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_NOTIFY_FILE HS_BULK_TYPE_FILE HS_CACHE_DIR HS_HWMON_DIR HS_MOUNTPOINT HS_ETC_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings HS_SCRIPTS=$SCRIPTS HS_MACHINE_FILE=$WORK/machine.toml HS_ETC_DIR=$WORK/etc
mkdir -p "$WORK/state" "$WORK/settings" "$WORK/etc" "$WORK/bin"
printf 'hostName = "h"\n' > "$WORK/machine.toml"
# stand-ins for mountpoint: the answer is a file of the test
printf '#!/usr/bin/env bash\n[ "$(cat "%s/mounted")" = yes ]\n' "$WORK" > "$WORK/bin/mountpoint"
chmod +x "$WORK/bin/mountpoint"
export PATH=$WORK/bin:$PATH

answer() {   # answer <side> <command...>
  local side=$1 rc=0; shift
  timeout 60 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
both() {   # both <what> <args...>: the script and the program, the same words
  local what=$1; shift
  answer sh bash "$SCRIPTS/admin-change.sh" "$@"
  answer rs "$bin" admin "$@"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}

echo "-- test push"
export HS_NOTIFY_FILE=$WORK/none
both "no push address" plan test-push
: > "$WORK/empty"; export HS_NOTIFY_FILE=$WORK/empty
both "an empty push address file" plan test-push
printf 'https://ntfy.sh/x\n' > "$WORK/notify"; export HS_NOTIFY_FILE=$WORK/notify
both "a push address in the file" plan test-push
export HS_NOTIFY_FILE=$WORK/none
printf 'https://ntfy.sh/y\n' > "$WORK/state/notify-url"
both "a push address as the setting" plan test-push
printf '\nsecond\n' > "$WORK/state/notify-url"
both "a setting whose first line is empty" plan test-push
rm -f "$WORK/state/notify-url"; printf 'https://ntfy.sh/z\n' > "$WORK/etc/notify-url"
both "a push address in the legacy file" plan test-push
rm -f "$WORK/etc/notify-url"
unset HS_NOTIFY_FILE

echo "-- pin MACs"
both "pin-macs" plan pin-macs

echo "-- the upload cache"
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_CACHE_DIR=$WORK/cache
both "no bulk-type file: zfs" plan cache-mover
printf 'zfs\n' > "$WORK/bulk-type"
both "zfs" plan cache-mover
printf 'snapraid\n' > "$WORK/bulk-type"; echo no > "$WORK/mounted"
both "snapraid, no cache mounted" plan cache-mover
echo yes > "$WORK/mounted"
both "snapraid, cache mounted" plan cache-mover
printf 'snapraid\nextra\n' > "$WORK/bulk-type"
both "a bulk-type with a second line" plan cache-mover
printf 'snapraid' > "$WORK/bulk-type"
both "a bulk-type without a line end" plan cache-mover
printf 'Snapraid\n' > "$WORK/bulk-type"
both "a bulk-type in other case" plan cache-mover

echo "-- the fans"
export HS_HWMON_DIR=$WORK/hwmon; mkdir -p "$HS_HWMON_DIR/hwmon0" "$HS_HWMON_DIR/hwmon1" "$HS_HWMON_DIR/other"
both "no fan controller" plan fans-clean
touch "$HS_HWMON_DIR/other/pwm1"
both "a pwm1 in a folder that is no hwmon" plan fans-clean
touch "$HS_HWMON_DIR/hwmon1/pwm1"
both "a fan controller" plan fans-clean
both "a fan controller, 3 seconds" plan fans-clean --seconds 3
both "a fan controller, 30 seconds" plan fans-clean --seconds 30
both "a fan controller, 08 seconds" plan fans-clean --seconds 08
both "2 seconds" plan fans-clean --seconds 2
both "31 seconds" plan fans-clean --seconds 31
both "100 seconds" plan fans-clean --seconds 100
both "a word for seconds" plan fans-clean --seconds abc
both "an empty value for seconds" plan fans-clean --seconds ""
both "a negative number of seconds" plan fans-clean --seconds -5
both "seconds with a space" plan fans-clean --seconds "1 2"
rm -f "$HS_HWMON_DIR/hwmon1/pwm1"
both "bad seconds before no controller" plan fans-clean --seconds 99

echo "-- what the program hands to the script"
both "an unknown action" plan frobnicate
both "no action" plan
both "seconds for another action" plan test-push --seconds 3
both "seconds without a value" plan fans-clean --seconds
both "an unknown option" plan fans-clean --evil 3
both "a second seconds" plan fans-clean --seconds 3 --seconds 4
both "an unknown verb" frobnicate test-push
both "start test-push (the script's)" start test-push

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys admin plan test-push
check_eq "the plan row runs hobnix admin plan <action>" "admin plan test-push" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
rm -f "$WORK/hobnix-words"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys admin start pin-macs
check_eq "the start row is still the script's" "" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
finish

#!/usr/bin/env bash
# hs sys ups status: the Rust operation (rust:ups, hobnix_core::ops "ups status") and scripts/ups.sh status side by side, over the same settings
# file and the same fake upsc. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a upsc that takes longer than 5 seconds (both give "reachable no"; the test would only wait);
#   - text that is not UTF-8 in the settings or in the answer of upsc (the program shows U+FFFD);
#   - a settings file that cannot be read (-f is true for root, so the case needs another user);
#   - the other words of scripts/ups.sh (show, power, event, deadline): the row has only `status`.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C

CONF=$WORK/ups.conf UPSC=$WORK/upsc OUT=$WORK/upsc.out
cat > "$UPSC" <<FAKE
#!/usr/bin/env bash
echo "\$*" > "$WORK/upsc-args"
[ -f "$OUT" ] || exit 1
cat "$OUT"
[ ! -f "$WORK/upsc-rc" ] || exit "\$(cat "$WORK/upsc-rc")"
FAKE
chmod +x "$UPSC"
answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <name of the ups asked for>: the settings are $CONF, the answer of upsc $OUT; both give 11 lines (1 when not configured)
  local env=(HS_UPS_CONF="$CONF" HS_UPSC="$UPSC")
  rm -f "$WORK/upsc-args"
  answer sh env "${env[@]}" bash "$SCRIPTS/ups.sh" status; local sh_args; sh_args=$(cat "$WORK/upsc-args" 2>/dev/null)
  rm -f "$WORK/upsc-args"
  answer rs env "${env[@]}" "$bin" ups status; local rs_args; rs_args=$(cat "$WORK/upsc-args" 2>/dev/null)
  same_answer "$1"
  check_eq "$1: upsc was asked the same" "$sh_args" "$rs_args"
  check_eq "$1: exit code" "0" "$(cat "$WORK/sh.rc")"
}
fresh() { rm -f "$CONF" "$OUT" "$WORK/upsc-rc"; }

echo "-- shell and Rust give the same lines"
fresh
compare "no settings file"
mkdir -p "$WORK/adir"; CONF_SAVE=$CONF; CONF=$WORK/adir
compare "the settings path is a folder"
CONF=$CONF_SAVE

printf 'name=ups\nshutdownMinutes=5\n' > "$CONF"
compare "configured, the driver is down (upsc fails)"
: > "$OUT"
compare "configured, upsc prints nothing"
printf '\n\n' > "$OUT"
compare "upsc prints only empty lines"

setups() { printf 'ups.status: %s\nbattery.charge: %s\nbattery.runtime: 1800\nups.load: 23\ninput.voltage: 231.0\nups.model: Back-UPS 700\n' "$1" "${2:-100}" > "$OUT"; }
for flags in OL "OB DISCHRG" "OB DISCHRG LB RB" "OL RB" LB "OL CHRG" DISCHRG "" "OLX" "ol" "RB" "OB  LB" " OL " "OL	RB"; do
  setups "$flags" 80
  compare "status flags '$flags'"
done

printf 'name=eaton-5px\n' > "$CONF"
setups OL 55
compare "another name"
printf 'shutdownMinutes=5\nname=late\nname=second\n' > "$CONF"
compare "the first name= line counts, not at the top"
printf 'name=\n' > "$CONF"
compare "an empty name is ups"
printf '  name=indented\nNAME=big\nxname=x\n' > "$CONF"
compare "name only at the start of a line, in lower case"
printf 'name=with space\r\n' > "$CONF"
compare "a name with a blank and a carriage return"
printf 'name=nonl' > "$CONF"
compare "a settings file without a final newline"
: > "$CONF"
compare "an empty settings file"

printf 'name=ups\n' > "$CONF"
printf 'ups.status: OL\nups.model: First\ndevice.model: Second\n' > "$OUT"
compare "ups.model first"
printf 'device.model: Dev\nups.model: Ups\nups.status: OL\n' > "$OUT"
compare "device.model first"
printf 'ups.model:\ndevice.model: Later\nups.status: OL\n' > "$OUT"
compare "an empty model gives way to the next"
printf 'ups.status: OL\nups.status: OB\nbattery.charge: 1\nbattery.charge: 2\n' > "$OUT"
compare "a key twice: the last wins"
printf 'ups.status:OL\nbattery.charge:   77   \nups.load : 5\nups.model: a: b\ninput.voltage: 230:\n' > "$OUT"
compare "colons and blanks as read splits them"
printf 'ups.status: OL:\nbattery.charge: ::\nbattery.runtime: 1 2:\nups.load: x::\ninput.voltage: :\nups.model: m :\n' > "$OUT"
compare "trailing colons"
printf '  ups.status: OL\nbattery.charge\nups.load\t: 9\nunknown.key: 1\nups.realpower: 100\n: v\n' > "$OUT"
compare "leading blanks, a key without a value, a tab, keys that are not used"
printf 'ups.status: OL\r\nbattery.charge: 99\r\n' > "$OUT"
compare "carriage returns stay in the values"
printf 'ups.status: OL\nbattery.charge: 50' > "$OUT"
compare "no newline at the end"
printf 'ups.status: OL\nbattery.charge: 50\n' > "$OUT"; echo 3 > "$WORK/upsc-rc"
compare "upsc prints and then fails: not reachable"
rm -f "$WORK/upsc-rc"

echo "-- no upsc at all"
printf 'name=ups\n' > "$CONF"; rm -f "$OUT"
answer sh env HS_UPS_CONF="$CONF" HS_UPSC="$WORK/none/upsc" bash "$SCRIPTS/ups.sh" status
answer rs env HS_UPS_CONF="$CONF" HS_UPSC="$WORK/none/upsc" "$bin" ups status
same_answer "upsc is not there"

echo "-- through the dispatcher"
setups OL 90
answer sh env HS_UPS_CONF="$CONF" HS_UPSC="$UPSC" bash "$SCRIPTS/ups.sh" status
for caller in web ui timer test; do
  answer rs env HOBNIX_BIN="$bin" HS_CALLER="$caller" HS_UPS_CONF="$CONF" HS_UPSC="$UPSC" bash "$SCRIPTS/lib/hs.sh" sys ups status
  same_answer "hs sys ups status with the program (HS_CALLER=$caller)"
done
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys ups status
check_eq "the row runs hobnix ups status" "ups status" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer fallback env HS_CALLER=test HS_UPS_CONF="$CONF" HS_UPSC="$UPSC" bash "$SCRIPTS/lib/hs.sh" sys ups status
  cp "$WORK/fallback.out" "$WORK/rs.out"; cp "$WORK/fallback.rc" "$WORK/rs.rc"
  same_answer "hs sys ups status without the program runs ups.sh"
fi
finish

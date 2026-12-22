#!/usr/bin/env bash
# The check of the shares that everybody may open, in the health check that Rust has taken over (hobnix_core::health, `hobnix health problems`) and
# scripts/health-check.sh --list side by side, over the same fake testparm, net and sharesec. The script also runs the areas that are not ported; the
# test compares only the lines of the keys share:*. The contract is the key and the text of each problem, in the same order, byte for byte. A root
# test: the check is skipped without root.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a share name with a glob character (the unquoted for-loop of the script expands it against the files of the folder it runs in);
#   - a share name that starts with a dash (sharesec takes it as an option).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/, or HOBNIX_BIN). Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
need_root
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_ACK_FILE=$WORK/ack HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks
AREAS='^share:'
DATA=$WORK/data
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp" "$WORK/bin" "$DATA/views"

cat > "$WORK/bin/testparm" <<'FAKE'
#!/usr/bin/env bash
[ "$*" = "-s --parameter-name=security" ] && cat "$WORK/data/security" 2>/dev/null
exit 0
FAKE
cat > "$WORK/bin/net" <<'FAKE'
#!/usr/bin/env bash
[ "$*" = "conf listshares" ] || exit 0
[ ! -e "$WORK/data/net-fails" ] || exit 1
cat "$WORK/data/shares" 2>/dev/null
FAKE
cat > "$WORK/bin/sharesec" <<'FAKE'
#!/usr/bin/env bash
[ "$2" = "--view" ] && cat "$WORK/data/views/$1" 2>/dev/null
exit 0
FAKE
# the program clears the environment of what it starts: the fakes carry the folder of the test in their text
sed -i "s#\$WORK#$WORK#g" "$WORK/bin/testparm" "$WORK/bin/net" "$WORK/bin/sharesec"
chmod +x "$WORK/bin/testparm" "$WORK/bin/net" "$WORK/bin/sharesec"
export PATH=$WORK/bin:$PATH

reset() { rm -rf "${DATA:?}"/*; mkdir -p "$DATA/views"; }
view() { printf '%b' "$2" > "$DATA/views/$1"; }
compare() {   # compare <what> <number of problems>
  bash "$SCRIPTS/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" > "$WORK/sh.out" || true
  "$bin" health problems </dev/null 2>"$WORK/rs.err" | grep -aE "$AREAS" > "$WORK/rs.out" || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 900) | rs $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}

echo "-- a domain"
reset
compare "no testparm answer" 0
echo ADS > "$DATA/security"
compare "a domain without shares" 0
printf 'media\ndocs\nold\ndenied\nindented\n' > "$DATA/shares"
view media 'ACL:S-1-1-0:ALLOWED/0x0/FULL\n'
view docs 'ACL:S-1-5-21-1-513:ALLOWED/0x0/FULL\n'
view old 'x\nACL:S-1-1-0:ALLOWED/0x0/READ'
view denied 'ACL:S-1-1-0:DENIED/0x0/FULL\n'
view indented ' ACL:S-1-1-0:ALLOWED/0x0/FULL\n'
compare "two shares are open" 2
printf 'a b\tc\n\n' > "$DATA/shares"
view a 'ACL:S-1-1-0:ALLOWED/0/F\n'; view b 'ACL:S-1-1-0:ALLOWED/0/F\n'; view c 'ACL:S-1-1-0:ALLOWED/0/F\n'
compare "names are split at blanks" 3
touch "$DATA/net-fails"
compare "net fails" 0
rm -f "$DATA/net-fails"

echo "-- not a domain"
printf 'USER\n' > "$DATA/security"
compare "security is USER" 0
printf 'ADS and more\n' > "$DATA/security"
compare "security is something else" 0
printf 'ADS\n\n\n' > "$DATA/security"
compare "ADS with empty lines after it" 3
finish

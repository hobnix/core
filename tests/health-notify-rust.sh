#!/usr/bin/env bash
# The check of the notification channels in the health check that Rust has taken over (hobnix_core::health, `hobnix health problems`) and
# scripts/health-check.sh --list side by side, over the same channel files, fake providers and capability file. The script also runs the areas that
# are not ported; the test compares only the lines of the key notify:no-outside-channel. The contract is the key and the text, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a caller that cannot read the channel folder (root reads everything; the check is skipped for the others, on both sides);
#   - a provider that hangs (the same limit on both sides, but not worth a test that waits);
#   - the settings of a channel on the environment of the provider (the script) or on its input (the program): the providers read both the same way.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_NOTIFY_SECOND_MIN HS_HEARTBEAT_URL HS_CHANNEL_STDIN HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test HS_NOTIFY_NO_SUDO=1
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_ACK_FILE=$WORK/ack HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks
export HS_NOTIFY_CHANNELS_DIR=$WORK/channels HS_NOTIFY_PROVIDERS=$WORK/prov HS_ETC_DIR=$WORK/etc
export HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=$WORK/none HS_CAPABILITIES_TSV_OVERLAY=$WORK/none
AREAS='^notify:'
C=$WORK/channels P=$WORK/prov
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp" "$WORK/etc" "$C" "$P"

provider() { printf '#!/usr/bin/env bash\n. "%s/lib/channel-stdin.sh"\n%s\n' "$SCRIPTS" "$2" > "$P/$1.sh"; }
conf() { printf '%b' "$2" > "$C/$1.conf"; }
# a fake provider whose `where` is the setting `room`, else inside
provider ntfy 'case "$1" in where) echo "${CH_room:-inside}" ;; esac'
provider email 'case "$1" in where) echo outside; exit 3 ;; esac'
provider silent 'exit 0'
reset() { rm -rf "${C:?}"; mkdir -p "$C"; echo notifications > "$HS_CAPABILITIES_FILE"; }
compare() {   # compare <what> <number of problems>
  bash "$SCRIPTS/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" > "$WORK/sh.out" || true
  "$bin" health problems </dev/null 2>"$WORK/rs.err" | grep -aE "$AREAS" > "$WORK/rs.out" || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 900) | rs $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}

echo "-- the capability"
reset
: > "$HS_CAPABILITIES_FILE"
compare "the capability is off" 0
echo notifications > "$HS_CAPABILITIES_FILE"
compare "no channel at all" 1

echo "-- the channels"
reset
conf lan 'provider=ntfy\nurl=http://192.168.1.5/t\n'
compare "a channel inside" 1
conf phone 'provider=ntfy\nroom=outside\n'
compare "a channel outside" 0
conf phone 'provider=ntfy\nroom=outside\nenabled=no\n'
compare "a channel outside that is off" 1
conf phone 'provider=ntfy\nroom=outside\ncategories=status,digest\n'
compare "a channel outside without alarms" 1
conf phone 'provider=ntfy\nroom=outside\ncategories=digest,alarm\n'
compare "alarm among the classes" 0
conf phone 'provider=ntfy\nroom=outside\ncategories=alarms\n'
compare "a class that only starts with alarm" 1
conf phone 'provider=email\n'
compare "outside whatever the exit code of the provider" 0
conf phone 'provider=silent\n'
compare "a provider that says nothing" 1
conf phone 'provider=nosuch\n'
compare "a provider that is not there" 1
conf phone 'provider=Bad_Name\n'
compare "a provider with a bad name" 1
conf phone 'provider=ntfy\nroom=outside\n'
conf aaa 'provider=ntfy\n'
compare "the outside one is not the first" 0
finish

#!/usr/bin/env bash
# hs sys config plan|start set <key> <value>: the Rust operation (rust:config, hobnix_core::ops "config set", an inline change of ADR 0046 C5)
# and `config-change.sh` side by side, on the same machine.toml (a copy of the example), the same fake network cards, zones and files. The
# contract of the rows is stdout and the exit code: both must be the same, byte for byte; after a start the machine.toml and the copy
# `machine.toml.before-config` too, and the files of the runtime settings. The other actions (sync, migrate) are handed to the script.
# Not compared: the lock itself (a unit test of hobnix-core; a hardware step races it), the text on stderr of a usage error, the time of the
# files, and the network of the server written by HS_HOST_NET with host bits (the script prints the text, the program the network).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, off Linux or without python3, the test is skipped (77).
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_JOB_ID HS_REGISTRY HS_SETTINGS_DIR HS_ITEMS_FILE HS_SCHEMA HS_GENERATED_DIR HS_CAPABILITIES_TSV_OVERLAY
export HS_LANG=en HS_PLAIN=1 LC_ALL=C PYTHONUTF8=1 HS_PYTHON=python3 HS_SCRIPTS="$root/scripts"
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_MACHINE_FILE=$WORK/machine.toml HS_MACHINE_EXAMPLE=$root/machine.toml.example
export HS_ILOCK_DIR=$WORK/lock HS_MACHINE_CACHE=off HS_CAPABILITIES_FILE=$WORK/caps HS_PACKAGES_DIR=$WORK/packages
export HS_SYS_NET=$WORK/net HS_ZONEINFO=$WORK/zoneinfo HS_SITE_NAME_FILE=$WORK/site-name HS_ADMIN_USER_FILE=$WORK/admin-user
mkdir -p "$HS_STATE_DIR/settings" "$HS_ETC_DIR" "$HS_ILOCK_DIR" "$HS_PACKAGES_DIR"
# the network: two physical cards (one with a cable), a bridge
for card in enp3s0 enp4s0; do mkdir -p "$HS_SYS_NET/$card/device"; done
printf '1\n' > "$HS_SYS_NET/enp3s0/carrier"; printf '0\n' > "$HS_SYS_NET/enp4s0/carrier"
mkdir -p "$HS_SYS_NET/br0"
mkdir -p "$HS_ZONEINFO/Europe"; : > "$HS_ZONEINFO/Europe/Vienna"; : > "$HS_ZONEINFO/UTC"
printf 'oldsite\n' > "$HS_SITE_NAME_FILE"; printf 'boss\n' > "$HS_ADMIN_USER_FILE"
# `hs sys config check` of the program is the script of the bash side
mkdir -p "$WORK/bin"
printf '#!/usr/bin/env bash\n[ "$1 $2 $3" = "sys config check" ] || exit 127\nexec bash "%s/config-read.sh" check\n' "$root/scripts" > "$WORK/bin/hs"
chmod +x "$WORK/bin/hs"; export HS_WEB_HS=$WORK/bin/hs

base() { cp "$HS_MACHINE_EXAMPLE" "$HS_MACHINE_FILE"; sed -i 's/CHANGEME/deadbeef/' "$HS_MACHINE_FILE"; }
answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then bash "$root/scripts/config-change.sh" "$@" 2>/dev/null </dev/null; else "$bin" config "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
state() { { cat "$HS_MACHINE_FILE" 2>/dev/null || echo "no machine.toml"; cat "$HS_STATE_DIR/machine.toml.before-config" 2>/dev/null || echo "no copy"; }; }
settings_state() { local f; for f in "$HS_STATE_DIR"/settings/*; do [ -e "$f" ] && printf '%s=%s\n' "${f##*/}" "$(cat "$f")"; done; return 0; }
# same <what> <words...>: both tools from the same machine.toml (the file as it is now); the answer and the files afterwards must be the same
same() {
  local what=$1; shift
  local keep a b fa fb sa sb
  keep=$(mktemp "$WORK/keep.XXXXXX"); cp "$HS_MACHINE_FILE" "$keep" 2>/dev/null || rm -f "$keep"
  rm -rf "$WORK/settings.keep"; cp -a "$HS_STATE_DIR/settings" "$WORK/settings.keep"
  rm -f "$HS_STATE_DIR/machine.toml.before-config"
  a=$(answer bash "$@"); fa=$(state); sa=$(settings_state)
  rm -f "$HS_STATE_DIR/machine.toml.before-config"
  rm -rf "$HS_STATE_DIR/settings"; cp -a "$WORK/settings.keep" "$HS_STATE_DIR/settings"
  if [ -f "$keep" ]; then cp "$keep" "$HS_MACHINE_FILE"; else rm -f "$HS_MACHINE_FILE"; fi
  b=$(answer rust "$@"); fb=$(state); sb=$(settings_state)
  rm -rf "$HS_STATE_DIR/settings"; cp -a "$WORK/settings.keep" "$HS_STATE_DIR/settings"
  check_eq "$what: answer" "$a" "$b"
  check_eq "$what: files afterwards" "$fa" "$fb"
  check_eq "$what: runtime settings afterwards" "$sa" "$sb"
  if [ -f "$keep" ]; then cp "$keep" "$HS_MACHINE_FILE"; rm -f "$keep"; fi
}

base
printf '%s\n' 'timeZone = "UTC"' 'syncEveryHours = 12' >> "$HS_MACHINE_FILE"
: > "$HS_CAPABILITIES_FILE"
for verb in plan start; do
  echo "-- $verb: a value of each type"
  same "$verb: a text" "$verb" set timeZone Europe/Vienna
  same "$verb: the same text" "$verb" set timeZone UTC
  same "$verb: a zone that is not there" "$verb" set timeZone Europe/Nowhere
  same "$verb: a zone with a slash at the start" "$verb" set timeZone /etc/passwd
  same "$verb: a text that the pattern refuses" "$verb" set timeZone 'a b'
  same "$verb: a text with a quote" "$verb" set siteName 'a"b'
  same "$verb: off" "$verb" set timeZone ""
  same "$verb: off an option that is not set" "$verb" set metricsDays ""
  same "$verb: a number" "$verb" set metricsDays 7
  same "$verb: a number that is none" "$verb" set metricsDays seven
  same "$verb: a number below the least" "$verb" set metricsDays 0
  same "$verb: a number with a leading zero" "$verb" set metricsDays 007
  same "$verb: one of the choices" "$verb" set syncEveryHours 8
  same "$verb: not one of the choices" "$verb" set syncEveryHours 5
  same "$verb: a flag" "$verb" set incusUi false
  same "$verb: a flag that is none" "$verb" set incusUi maybe
  same "$verb: the terminal on" "$verb" set webTerminal true
  same "$verb: snapshots off" "$verb" set shareSnapshots false
  same "$verb: a value with a newline" "$verb" set timeZone $'Europe/Vienna\nx = 1'
  same "$verb: a value with a tab" "$verb" set timeZone $'Europe/Vienna\t'
  echo "-- $verb: the range of the router"
  same "$verb: a range" "$verb" set dhcpRange "110 120"
  same "$verb: a range with a dash" "$verb" set dhcpRange 110-120
  same "$verb: a range with brackets" "$verb" set dhcpRange "[110, 120]"
  same "$verb: a range with zeros" "$verb" set dhcpRange "010 020"
  same "$verb: a range the wrong way round" "$verb" set dhcpRange "120 110"
  same "$verb: a range of one number" "$verb" set dhcpRange 110
  same "$verb: a range too high" "$verb" set dhcpRange "1 255"
  same "$verb: the same range" "$verb" set dhcpRange "100 199"
  same "$verb: a range off" "$verb" set dhcpRange ""
  echo "-- $verb: the networks of the shares"
  same "$verb: networks" "$verb" set smbAllow "10.10.10.0/24 127.0.0.1"
  same "$verb: a network with host bits" "$verb" set smbAllow "10.0.0.1/24"
  same "$verb: an address with a zero in front" "$verb" set smbAllow "10.0.0.01"
  same "$verb: a mask" "$verb" set smbAllow "10.0.0.0/255.255.255.0"
  same "$verb: spaces only" "$verb" set smbAllow "       "
  same "$verb: smbAllow off" "$verb" set smbAllow ""
  HS_HOST_NET=192.168.1.0/24 same "$verb: the own network is not in the list" "$verb" set smbAllow "10.10.10.0/24"
  HS_HOST_NET=192.168.1.0/24 same "$verb: the own network is in the list" "$verb" set smbAllow "192.168.0.0/16"
  HS_HOST_NET=nonsense same "$verb: the own network is no network" "$verb" set smbAllow "10.10.10.0/24"
  echo "-- $verb: the network card"
  same "$verb: a card without a cable" "$verb" set nic enp4s0
  same "$verb: a card with the name typed" "$verb" set nic enp4s0 --confirm enp4s0
  same "$verb: a card with another name typed" "$verb" set nic enp4s0 --confirm enp3s0
  same "$verb: the card it is" "$verb" set nic enp3s0 --confirm enp3s0
  same "$verb: a card that is not there" "$verb" set nic enp9s0 --confirm enp9s0
  same "$verb: a bridge" "$verb" set nic br0 --confirm br0
  same "$verb: a name that is none" "$verb" set nic 'a b'
  same "$verb: the card off" "$verb" set nic ""
  echo "-- $verb: the site name"
  same "$verb: a site name, the gateway is off" "$verb" set siteName newsite
  printf 'gateway\n' > "$HS_CAPABILITIES_FILE"
  same "$verb: a site name, the gateway is on" "$verb" set siteName newsite
  printf 'siteName = "inmachine"\n' >> "$HS_MACHINE_FILE"
  same "$verb: a site name, the gateway is on, an old one" "$verb" set siteName newsite
  : > "$HS_CAPABILITIES_FILE"
  base; printf '%s\n' 'timeZone = "UTC"' 'syncEveryHours = 12' >> "$HS_MACHINE_FILE"
done

echo "-- options that cannot be changed here"
for verb in plan start; do
  same "$verb: an option that is not settable" "$verb" set hostId 1234
  same "$verb: a secret" "$verb" set notifyUrl https://example.org
  same "$verb: an option that is none" "$verb" set nothing 1
  same "$verb: a list" "$verb" set sshKeys x
done

echo "-- runtime settings"
for verb in plan start; do
  rm -f "$HS_STATE_DIR"/settings/* "$HS_ETC_DIR"/login-message
  same "$verb: a setting that is not set yet" "$verb" set language de
  same "$verb: a value that is not one of the choices" "$verb" set language fr
  same "$verb: off a setting that is not set" "$verb" set language ""
  same "$verb: a colour" "$verb" set webAccent '#112233'
  same "$verb: a colour that is none" "$verb" set webAccent red
  same "$verb: a text with a space" "$verb" set webAccent 'a b'
  printf 'de\n' > "$HS_STATE_DIR/settings/language"
  same "$verb: the value it has" "$verb" set language de
  same "$verb: another value" "$verb" set language en
  same "$verb: off a setting that is set" "$verb" set language ""
  printf 'on\n' > "$HS_ETC_DIR/login-message"
  same "$verb: a value only the old file has: the same" "$verb" set loginMessage true
  same "$verb: a value only the old file has: another" "$verb" set loginMessage false
  same "$verb: a value only the old file has: off" "$verb" set loginMessage ""
  rm -f "$HS_STATE_DIR"/settings/* "$HS_ETC_DIR"/login-message
done


echo "-- apply: several options in one plan and one start"
base; printf '%s\n' 'timeZone = "UTC"' 'syncEveryHours = 12' >> "$HS_MACHINE_FILE"
rm -f "$HS_STATE_DIR"/settings/* "$HS_ETC_DIR"/login-message
for verb in plan start; do
  same "$verb: one option" "$verb" apply --set syncEveryHours=8
  same "$verb: two options of machine.toml" "$verb" apply --set syncEveryHours=8 --set timeZone=Europe/Vienna
  same "$verb: a setting and an option" "$verb" apply --set language=de --set syncEveryHours=8
  same "$verb: settings only" "$verb" apply --set language=de --set webAccent='#112233'
  same "$verb: an option off and one on" "$verb" apply --set timeZone= --set metricsDays=7
  same "$verb: the range with its note" "$verb" apply --set dhcpRange="110 120" --set metricsDays=7
  same "$verb: a value with a space" "$verb" apply --set siteName=newsite --set dhcpRange="110-120"
  same "$verb: the card with its name" "$verb" apply --set nic=enp4s0 --set metricsDays=7 --confirm enp4s0
  same "$verb: the card without its name" "$verb" apply --set nic=enp4s0 --set metricsDays=7
  same "$verb: the card with another name" "$verb" apply --set nic=enp4s0 --confirm enp3s0
  same "$verb: the list of networks" "$verb" apply --set smbAllow="10.10.10.0/24 127.0.0.1" --set incusUi=false
  same "$verb: a second option that is refused" "$verb" apply --set metricsDays=7 --set syncEveryHours=5
  same "$verb: the first option that is refused" "$verb" apply --set metricsDays=0 --set syncEveryHours=8
  same "$verb: an option twice" "$verb" apply --set metricsDays=7 --set metricsDays=8
  same "$verb: a pair without an equals sign" "$verb" apply --set metricsDays=7 --set nothing
  same "$verb: a pair that is refused before a bad argument" "$verb" apply --set metricsDays=0 --bogus
  same "$verb: a good pair before a bad argument" "$verb" apply --set metricsDays=7 --bogus
  same "$verb: a bad argument first" "$verb" apply --bogus --set metricsDays=7
  same "$verb: --set without a pair" "$verb" apply --set metricsDays=7 --set
  same "$verb: --confirm without a name" "$verb" apply --set metricsDays=7 --confirm
  same "$verb: nothing to set" "$verb" apply
  same "$verb: an option that does not change" "$verb" apply --set timeZone=UTC --set metricsDays=7
  same "$verb: a value with a line end" "$verb" apply --set $'timeZone=a\nmetricsDays=7'
  same "$verb: a value that is no TOML after another change" "$verb" apply --set timeZone=Europe/Vienna --set metricsDays=012
  same "$verb: an option that is not settable" "$verb" apply --set hostId=1
done
base; printf '%s\n' 'timeZone = "UTC"' 'bogusTypoOption = 1' >> "$HS_MACHINE_FILE"
same "start: the check fails and settings are not written" start apply --set syncEveryHours=8 --set language=de

echo "-- the arguments"
for verb in plan start; do
  same "$verb: no key" "$verb" set
  same "$verb: no value" "$verb" set timeZone
  same "$verb: an option that is none" "$verb" set timeZone UTC --force
  same "$verb: confirm without a name" "$verb" set timeZone UTC --confirm
  same "$verb: an action that is none" "$verb" nonsense
  same "$verb: no action" "$verb"
  same "$verb: sync is the script's" "$verb" sync
  same "$verb: migrate is the script's" "$verb" migrate
done

echo "-- no machine.toml"
rm -f "$HS_MACHINE_FILE"
for verb in plan start; do same "$verb: no file" "$verb" set timeZone Europe/Vienna; done

echo "-- a file that the check refuses is put back"
base; printf '%s\n' 'timeZone = "UTC"' 'bogusTypoOption = 1' >> "$HS_MACHINE_FILE"
same "start: the check fails" start set syncEveryHours 8
base; printf 'timeZone = \n' >> "$HS_MACHINE_FILE"
same "start: a file that does not parse" start set syncEveryHours 8
finish; exit $?

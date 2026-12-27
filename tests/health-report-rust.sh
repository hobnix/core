#!/usr/bin/env bash
# A real run of `scripts/health-check.sh` with the program (`hobnix health report`: heartbeat, held messages, the send decision, the message,
# health.state) and without it, each on its own copy of the same state with fake providers, a fake `logger`, a fake event writer, a fake
# `zpool` and a fake storage-incident script: the output, the exit code, what the providers were asked, the journal, the events and what is left
# on disk are compared byte for byte. Then the way back: a program that fails, is older or is gone leaves the script to do all of it.
# Not compared: the name and first line of a held message (process id and time).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_NOTIFY_SECOND_MIN HS_HEARTBEAT_URL HS_NOTIFY_KEYS HS_NOTIFY_STRICT NTFY_TIMEOUT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C.UTF-8 TZ=UTC HS_NOW=1800000000 HS_CALLER=test HS_NOTIFY_NO_SUDO=1 HS_SCRIPTS=$SCRIPTS NTFY_HOST=Home
BIN=$WORK/bin P=$WORK/prov TEMPLATE=$WORK/template
mkdir -p "$BIN" "${P:?}" "$TEMPLATE"
export PATH=$BIN:$PATH HS_NOTIFY_PROVIDERS=$P HS_EVENT_NOROOT=1 HS_PYTHON=$WORK/fake-python
printf '#!/usr/bin/env bash\n[ "${2:-}" = emit ] || exit 0\nshift 2\necho "$*" >> "%s/events.log"\n' "$WORK" > "$WORK/fake-python"
printf '#!/usr/bin/env bash\necho "$*" >> "%s/journal.log"\n' "$WORK" > "$BIN/logger"
printf '#!/usr/bin/env bash\nexit 1\n' > "$BIN/mountpoint"
# one degraded pool when the file $WORK/degraded exists
cat > "$BIN/zpool" <<ZPOOL
#!/usr/bin/env bash
[ -f "$WORK/degraded" ] || exit 0
case "\$*" in
  "list -H -o name") echo tank ;;
  "status -x tank") echo "pool: tank is DEGRADED" ;;
  "list -H -o health tank") echo DEGRADED ;;
  "status tank") echo "  scan: scrub in progress" ;;
esac
ZPOOL
printf '#!/usr/bin/env bash\n[ "$1" = --alert-line ] && echo "Guided steps: hs storage incident"\n' > "$WORK/incident.sh"
export HS_STORAGE_INCIDENT=$WORK/incident.sh
chmod +x "$WORK/fake-python" "$BIN/logger" "$BIN/mountpoint" "$BIN/zpool" "$WORK/incident.sh"

# the program, and a note that it was asked
printf '#!/usr/bin/env bash\necho "$1 $2" >> "%s/called.log"\nexec "%s" "$@"\n' "$WORK" "$bin" > "$WORK/hobnix"
# `health report` only: notify.sh asks the program too and takes 75 as "not done"
printf '#!/usr/bin/env bash\n[ "$1 $2" = "health report" ] || exit 75\ncat >/dev/null\nexit 101\n' > "$WORK/broken"
printf '#!/usr/bin/env bash\n[ "$1 $2" = "health report" ] || exit 75\necho "usage: hobnix health ..." >&2\nexit 1\n' > "$WORK/older"
chmod +x "$WORK/hobnix" "$WORK/broken" "$WORK/older"

LOGLINE='printf "%s|cat=%s|url=%s|timeout=%s\n" "$*" "${CH_CATEGORY:-}" "${CH_url:-}" "${NTFY_TIMEOUT:-}" >> "'"$WORK"'/asked.log"'
provider() { printf '#!/usr/bin/env bash\n. "%s/lib/channel-stdin.sh"\n%s\n' "$SCRIPTS" "$2" > "$P/$1.sh"; }
provider good 'case "$1" in send) '"$LOGLINE"'; exit 0 ;; caps) echo "alarm status heartbeat digest" ;; esac'
provider bad 'case "$1" in send) '"$LOGLINE"'; echo "502 Bad Gateway" >&2; exit 1 ;; caps) echo "alarm status heartbeat digest" ;; esac'

chan() {   # chan <name> <provider> <categories>
  printf 'provider=%s\nenabled=yes\nminprio=min\nquiet=respect\ncategories=%s\nurl=https://example.org/%s-0123456789abcdef\n' "$2" "$3" "$1" > "$TEMPLATE/channels/$1.conf"
}
template() {   # template <provider of main>: the channels and an empty state
  rm -rf "${TEMPLATE:?}"; mkdir -p "$TEMPLATE/state" "$TEMPLATE/channels" "$TEMPLATE/held" "$TEMPLATE/run" "$TEMPLATE/temp"
  : > "$TEMPLATE/channels/.migrated"; : > "$TEMPLATE/caps"; chmod 700 "$TEMPLATE/channels"
  chan main "$1" alarm,status
  chan beat good heartbeat
}
problems() { printf 'soon\t2027-02-10\t\ndue\t2027-01-18\t\nold\t2026-12-01\tpay\n' > "$TEMPLATE/state/expiry"; : > "$TEMPLATE/run/storage-locked"; }
state() { local t=$1; shift; { echo "$t"; printf '%s\n' "$@"; } > "$TEMPLATE/health.state"; }
snapshot() {
  local side=$1 dir=$WORK/$1 f
  { echo "== state"; cat "$dir/health.state" 2>/dev/null
    echo "== results"; cat "$dir/channels/.results" 2>/dev/null
    echo "== told"; cat "$dir/channels/.told" 2>/dev/null
    echo "== since"; cat "$dir/since" 2>/dev/null
    echo "== held"; for f in "$dir"/held/*.msg; do [ -e "$f" ] || continue; sed '1s/^[0-9][0-9]:[0-9][0-9]$/HH:MM/' "$f"; echo "--"; done
    echo "== asked"; cat "$WORK/asked.log" 2>/dev/null
    echo "== journal"; cat "$WORK/journal.log" 2>/dev/null
    echo "== events"; sort "$WORK/events.log" 2>/dev/null
  } | sed "s#$dir#X#g" > "$WORK/$side.snap"
}
runside() {   # runside <side> <program>: the same template, a real run of the script
  local side=$1 dir=$WORK/$1
  rm -rf "${dir:?}"; cp -a "$TEMPLATE" "$dir"; rm -f "$WORK/events.log" "$WORK/journal.log" "$WORK/asked.log" "$WORK/called.log"
  HOBNIX_BIN=$2 HS_STATE_DIR=$dir/state HS_RUN_DIR=$dir/run HS_TEMP_ROOT=$dir/temp HS_BACKUP_STATE=$dir/none HS_SELFTEST_STATE=$dir/none \
    HS_HEALTH_STATE=$dir/health.state HS_ACK_FILE=$dir/ack HS_SINCE_FILE=$dir/since HS_NOTIFY_CHANNELS_DIR=$dir/channels HS_HELD_DIR=$dir/held \
    HS_METRICS_DIR=$dir/none HS_REPO=$dir/norepo HS_UPS_CONF=$dir/none HS_MACHINE_FILE=$dir/machine.toml HS_BULK_TYPE_FILE=$dir/bulk-type \
    HS_SCRUB_STATE=$dir/scrub.state HS_DISKS_ROOT=$dir/disks HS_EXPIRY_TODAY=2027-01-15 HS_CAPABILITIES_FILE=$dir/caps \
    HS_CAPABILITIES_TSV=$dir/none HS_CAPABILITIES_TSV_OVERLAY=$dir/none HS_INCIDENT_PAUSED=$dir/paused HS_BULK_PAUSE=$dir/pause \
    bash "$SCRIPTS/health-check.sh" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err"
  echo $? > "$WORK/$side.rc"
  cp "$WORK/called.log" "$WORK/$side.called" 2>/dev/null || : > "$WORK/$side.called"
  snapshot "$side"
}
same() {   # same <what> [program of the second side]
  local what=$1 program=${2:-$WORK/hobnix}
  runside sh "$WORK/no-program"; runside rs "$program"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same output: $what"
  else fail "output differs: $what: sh rc $(cat "$WORK/sh.rc") $(head -c 700 "$WORK/sh.out") | rs rc $(cat "$WORK/rs.rc") $(head -c 700 "$WORK/rs.out") $(head -c 300 "$WORK/rs.err")"; fi
  if cmp -s "$WORK/sh.snap" "$WORK/rs.snap"; then pass "same state: $what"; else fail "state differs: $what: $(diff "$WORK/sh.snap" "$WORK/rs.snap" | head -c 900)"; fi
}
asked_program() { check_eq "$1: the program was asked" "health report" "$(cat "$WORK/rs.called")"; }
told() { check "$1" grep -q -- "$2" "$WORK/rs.snap"; }

echo "-- what is sent"
template good; problems
same "no state: needs attention"; asked_program "needs attention"
told "the message went out" "Needs attention"
told "the heartbeat has the short time limit" "cat=heartbeat.*timeout=15"
state 1799999000 expiry:due:due expiry:old:expired expiry:soon:soon storage:locked
same "the same set a moment ago: nothing to send"
state 1799999000 storage:locked expiry:soon:soon expiry:old:expired expiry:due:due
same "the same set in another order: nothing to send"
state $((1800000000 - 90000)) expiry:due:due expiry:old:expired expiry:soon:soon storage:locked
same "the same set a day ago: still open"
told "it says still open" "Still open"
printf 'expiry:soon:soon\t1700000000\t-\tann\n' > "$TEMPLATE/state/ack"; cp "$TEMPLATE/state/ack" "$TEMPLATE/ack"
state 1799999000 expiry:due:due
same "one acknowledged, the set changed"
template good; state 1799999000 expiry:due:due
same "all clear"
told "it says all clear" "All clear"
template good
same "no problem and no state: nothing to send"
echo "-- a storage incident"
template good; : > "$WORK/degraded"
same "a degraded pool"; told "the guided steps line" "Guided steps"
rm -f "$WORK/degraded"
echo "-- held messages go out"
template good; printf '08:00\nmain\ndefault\ninfo\nEarlier\n\nheld in the night\n' > "$TEMPLATE/held/1.msg"
HS_QUIET_HOURS=22:00-07:00 HS_NOW_HM=12:00 same "outside the quiet hours"
echo "-- a channel that fails"
template bad; problems
same "nobody takes the message"
echo "-- the way back"
template good; problems
same "a program that dies" "$WORK/broken"
same "a program without the command" "$WORK/older"
same "a program that is gone" "$WORK/gone"
finish

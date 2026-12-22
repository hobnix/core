#!/usr/bin/env bash
# `hobnix notify send` (hobnix_core::ops::notify::send::deliver) and `scripts/notify.sh`, each on its own copy of the same state with fake
# providers, a fake `logger` and a fake event writer: the answer (stdout, exit code), what every provider was asked, the journal lines, the
# events, and what is left on disk (`.results`, `.told`, the held messages) are compared byte for byte.
# A secret reaches a provider on its input in the program and in its environment in the script; the fake providers read both and log the
# same line, so what they were asked is the same. The canary at the end looks for the secret in the environment, the output and the events.
# Not compared, because the program does what the script cannot:
#   - the reason and the detail of a failed send whose error holds the address of the channel: the script keeps all the error output of the
#     provider (and hides addresses in `.results`), the program one line of it with every secret and its parts taken out (`<masked>`).
#     Cases whose error is one short line without an address compare everything, `.results`, events and journal included;
#   - a provider that does not exist: the script gives bash's own words as the reason, the program says `no answer`;
#   - the name of a held message (it has the process id and the time) and the time of its first line, which are replaced.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_NOTIFY_SECOND_MIN HS_HEARTBEAT_URL HS_CHANNEL_STDIN HS_NOTIFY_CHANNEL HS_QUIET_HOURS HS_NOW_HM HS_NOTIFY_KEYS HS_NOTIFY_STRICT HS_HELD_MAX
BIN=$WORK/bin P=$WORK/prov TEMPLATE=$WORK/template
mkdir -p "$BIN" "${P:?}" "$TEMPLATE"
export HS_LANG=en HS_PLAIN=1 LC_ALL=C.UTF-8 HS_NOTIFY_NO_SUDO=1 HS_SCRIPTS=$SCRIPTS NTFY_HOST=Home TZ=UTC HS_NOW=1700000000
export HS_EVENT_NOROOT=1 HS_PYTHON=$WORK/fake-python HS_NOTIFY_PROVIDERS=$P PATH=$BIN:$PATH
# the files the fakes write to; they are moved to the name of the side after each run (a program is not told which side it is on)
printf '#!/usr/bin/env bash\n[ "${2:-}" = emit ] || exit 0\nshift 2\necho "$*" >> "%s/events.log"\n' "$WORK" > "$WORK/fake-python"
printf '#!/usr/bin/env bash\necho "$*" >> "%s/journal.log"\n' "$WORK" > "$BIN/logger"
chmod +x "$WORK/fake-python" "$BIN/logger"

provider() { printf '#!/usr/bin/env bash\n. "%s/lib/channel-stdin.sh"\n%s\n' "$SCRIPTS" "$2" > "$P/$1.sh"; }
# what the provider was asked: its words, the category, the payload file and the address it holds (a secret, on its input or in its environment)
LOGLINE='printf "%s|cat=%s|payload=%s|url=%s\n" "$*" "${CH_CATEGORY:-}" "${CH_PAYLOAD_FILE:-}" "${CH_url:-}" >> "'"$WORK"'/asked.log"; printf "%s\n" "$(env | grep -c CANARY || true)" >> "'"$WORK"'/envcanary.log"'
provider good 'case "$1" in send) '"$LOGLINE"'; exit 0 ;; caps) echo "alarm status heartbeat digest" ;; esac'
provider bad 'case "$1" in send) '"$LOGLINE"'; echo "502 Bad Gateway" >&2; exit 1 ;; caps) echo "alarm status heartbeat digest" ;; esac'
provider mute 'case "$1" in send) '"$LOGLINE"'; exit 1 ;; caps) echo "alarm status heartbeat digest" ;; esac'
provider leaky 'case "$1" in send) '"$LOGLINE"'; echo "cannot reach $CH_url (token ${CH_url##*/})" >&2; echo second line >&2; exit 1 ;; caps) echo "alarm status heartbeat digest" ;; esac'

chan() {   # chan <name> <provider> <enabled> <minprio> <quiet> <categories>
  printf 'provider=%s\nenabled=%s\nminprio=%s\nquiet=%s\ncategories=%s\nurl=https://example.org/%s-0123456789abcdef\n' "$2" "$3" "$4" "$5" "$6" "$1" > "$TEMPLATE/channels/$1.conf"
}
setup() {   # setup <side>: a fresh copy of the template; the fakes start empty
  local dir=$WORK/$1
  rm -rf "${dir:?}"; cp -a "$TEMPLATE" "$dir"
  rm -f "$WORK/events.log" "$WORK/journal.log" "$WORK/asked.log" "$WORK/envcanary.log"
}
template() {   # template <channel lines...>: the channels of the next cases
  rm -rf "${TEMPLATE:?}"; mkdir -p "$TEMPLATE/state" "$TEMPLATE/channels" "$TEMPLATE/held"; : > "$TEMPLATE/channels/.migrated"
  chmod 700 "$TEMPLATE/channels"
}
snapshot() {   # snapshot <side>: everything a run left
  local side=$1 dir=$WORK/$1 f
  { echo "== results"; cat "$dir/channels/.results" 2>/dev/null
    echo "== told"; cat "$dir/channels/.told" 2>/dev/null
    echo "== modes"; ( cd "$dir/channels" && find . -mindepth 1 -maxdepth 1 -printf '%m %f\n' | LC_ALL=C sort )
    echo "== held"; for f in "$dir"/held/*.msg; do [ -e "$f" ] || continue; sed '1s/^[0-9][0-9]:[0-9][0-9]$/HH:MM/' "$f"; echo "--"; done | cat
    echo "== asked"; cat "$WORK/asked.log" 2>/dev/null
    echo "== journal"; cat "$WORK/journal.log" 2>/dev/null
    echo "== events"; cat "$WORK/events.log" 2>/dev/null
  } > "$WORK/$side.snap"
}
runside() {   # runside <side> <words...>
  local side=$1; shift
  export HS_STATE_DIR=$WORK/$side/state HS_ETC_DIR=$WORK/$side/etc HS_NOTIFY_CHANNELS_DIR=$WORK/$side/channels HS_HELD_DIR=$WORK/$side/held
  if [ "$side" = sh ]; then bash "$SCRIPTS/notify.sh" "$@" </dev/null >"$WORK/$side.out" 2>/dev/null; echo $? > "$WORK/$side.rc"
  else "$bin" notify send "$@" </dev/null >"$WORK/$side.out" 2>/dev/null; echo $? > "$WORK/$side.rc"; fi
  snapshot "$side"
}
same() {   # same <what> <exit code> <words...>   (LOOSE=1: the reason and the detail of a failure with an address in it are not compared)
  local what=$1 code=$2; shift 2
  setup sh; runside sh "$@"
  setup rs; runside rs "$@"
  if [ -n "${LOOSE:-}" ]; then
    for side in sh rs; do sed -i -e '/^== journal/,$d' -e '/^main\t[0-9]*\tfailed\t/d' "$WORK/$side.snap"; done
  fi
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same answer: $what"
  else fail "answer differs: $what: sh rc $(cat "$WORK/sh.rc") | rs rc $(cat "$WORK/rs.rc")"; fi
  if cmp -s "$WORK/sh.snap" "$WORK/rs.snap"; then pass "same state: $what"; else fail "state differs: $what: $(diff "$WORK/sh.snap" "$WORK/rs.snap" | head -c 900)"; fi
  check_eq "$what: exit code" "$code" "$(cat "$WORK/sh.rc")"
}

template
chan main good yes min respect alarm,status,digest
chan second good yes high respect alarm,status
chan phone good yes low ignore alarm,status,heartbeat
chan off good no min respect alarm,status,digest
echo "-- the channels in turn"
same "a default message" 0 "Title" "A message"
same "a high message" 0 "Title" "A message" high
same "an urgent message" 0 --category alarm "Disk" "It is down"
same "a low message" 0 "Title" "A message" low
same "a payload file" 0 --payload-file /tmp/event.json "Title" "A message" high
same "markdown in the journal" 0 "Title" $'**Bold** with `code`\nsecond line' high
echo "-- failures"
template; chan main good yes min respect alarm,status,digest; chan second bad yes min respect alarm,status
same "one channel fails with one short line" 0 "Title" "A message"
template; chan main bad yes min respect alarm,status,digest; chan second mute yes min respect alarm,status
same "every channel fails" 0 "Title" "A message"
HS_NOTIFY_STRICT=1 same "every channel fails, strict" 1 "Title" "A message"
template; chan main good yes min respect alarm,status,digest; chan second mute yes min respect alarm,status
HS_NOTIFY_STRICT=1 same "one takes it, strict" 0 "Title" "A message"
template; chan main leaky yes min respect alarm,status,digest; chan second good yes min respect alarm,status
LOOSE=1 same "an error that holds the address" 0 "Title" "A message"
echo "-- who was told"
template; chan main good yes min respect alarm,status,digest; chan second mute yes min respect alarm,status; chan phone good yes low ignore alarm,status
HS_NOTIFY_KEYS=disk:sda:smart,pool:tank same "the problems the message is about" 0 --category problem "Problems" "Two problems" high
template; chan main mute yes min respect alarm,status,digest
HS_NOTIFY_KEYS=disk:sda:smart same "nobody took it" 0 --category problem "Problems" "One" high
echo "-- no channel, a disabled one, the heartbeat"
template
same "no channel at all" 0 "Title" "A message"
template; chan off good no min respect alarm,status,digest
same "only a disabled channel" 0 "Title" "A message"
template; chan main good yes min respect alarm,status,digest; chan phone good yes low ignore alarm,status,heartbeat
same "the heartbeat" 0 --category heartbeat "alive" "ping"
echo "-- the quiet hours"
template; chan main good yes min respect alarm,status,digest; chan phone good yes low ignore alarm,status,heartbeat; chan mail good yes default respect digest
export HS_QUIET_HOURS=22:00-07:00
HS_NOW_HM=23:30 same "a default message is held" 0 "Title" "A message"
HS_NOW_HM=23:30 same "a high message goes at once" 0 "Title" "A message" high
HS_NOW_HM=23:30 same "the heartbeat is not held" 0 --category heartbeat "alive" "ping"
HS_NOW_HM=23:30 HS_HELD_MAX=2 same "the newest of the held stay" 0 "Title" "A message"
printf '09:00\nlow\ninfo\nOne\nfirst **text**\nmore\n' > "$TEMPLATE/held/1-1-1.msg"
printf '09:10\nlow\ninfo\nTwo\nsecond `text`\n' > "$TEMPLATE/held/2-1-1.msg"
HS_NOW_HM=23:30 same "held messages wait in the quiet hours" 0 "Title" "A message"
HS_NOW_HM=12:00 same "the digest goes first when the window is over" 0 "Title" "A message"
HS_NOW_HM=12:00 same "a flush sends the digest" 0 --flush
HS_NOW_HM=23:30 same "a flush in the quiet hours does nothing" 0 --flush
template; chan main mute yes min respect alarm,status,digest; chan mail mute yes default respect digest
printf '09:00\nlow\ninfo\nOne\nfirst\n' > "$TEMPLATE/held/1-1-1.msg"
HS_NOW_HM=12:00 same "a digest that nobody took stays held" 0 --flush
unset HS_QUIET_HOURS
echo "-- usage"
same "no words" 1
same "one word" 1 "T"
same "flush with words" 1 --flush "T" "m"
echo "-- the secret never leaves its input"
template; chan main bad yes min respect alarm,status,digest
setup rs
export HS_STATE_DIR=$WORK/rs/state HS_ETC_DIR=$WORK/rs/etc HS_NOTIFY_CHANNELS_DIR=$WORK/rs/channels HS_HELD_DIR=$WORK/rs/held
printf 'url=https://example.org/CANARY-0123456789abcdef\n' >> "$WORK/rs/channels/main.conf"
out=$("$bin" notify send "Title" "A message" 2>&1; echo "rc=$?")
check_eq "the send is done" "rc=0" "$(printf '%s\n' "$out" | tail -n1)"
if grep -q 'url=https://example.org/CANARY-0123456789abcdef' "$WORK/asked.log"; then pass "the address reached the provider on its input"; else fail "the provider did not get it: $(cat "$WORK/asked.log")"; fi
check_eq "the address is in no environment of the provider" "0" "$(sort -u "$WORK/envcanary.log" | tr -d '\n')"
case "$out$(cat "$WORK/events.log" "$WORK/journal.log" "$WORK/rs/channels/.results" 2>/dev/null)" in *CANARY*) fail "the canary is in the output, the events, the journal or the results" ;; *) pass "the canary is in no output, event, journal line or result" ;; esac
finish

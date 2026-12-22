#!/usr/bin/env bash
# `hobnix notify send --dry-run` (hobnix_core::ops::notify::send) and `scripts/notify.sh --dry-run`, side by side over the same channels, quiet
# hours and held messages: stdout and exit code byte for byte. Nothing is sent, held or written by either.
# Not compared:
#   - the time in the footer of the body (`_host · 2026-12-22 18:30_`): both ask `date`; it is replaced by `TIME` on both sides and the shape
#     of the footer is checked on its own;
#   - the sudo that the script asks for when it cannot read the channel files (`chan_need_root`): the test runs as the user that owns them;
#   - the sending (no --dry-run): the program says nothing was done (exit 75) and the script sends (checked here: exit code 75, no output).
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_NOTIFY_SECOND_MIN HS_HEARTBEAT_URL HS_CHANNEL_STDIN HS_NOTIFY_CHANNEL HS_QUIET_HOURS HS_NOW_HM
export HS_LANG=en HS_PLAIN=1 LC_ALL=C.UTF-8 HS_NOTIFY_NO_SUDO=1 HS_SCRIPTS=$SCRIPTS NTFY_HOST=Home TZ=UTC
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_NOTIFY_CHANNELS_DIR=$WORK/channels HS_HELD_DIR=$WORK/held
C=$WORK/channels
mkdir -p "$WORK/state/settings" "$WORK/etc" "${C:?}" "$WORK/held"
: > "$C/.migrated"
chan() {   # chan <name> <enabled> <minprio> <quiet> <categories>
  printf 'provider=ntfy\nenabled=%s\nminprio=%s\nquiet=%s\ncategories=%s\nurl=https://example.org/%s\n' "$2" "$3" "$4" "$5" "$1" > "$C/$1.conf"
}
chan main yes min respect alarm,status,digest
chan second yes high respect alarm,status
chan phone yes low ignore alarm,status,heartbeat
chan off no min respect alarm,status,digest
chan mail yes default respect digest

norm() { sed -E 's/ · [0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}_/ · TIME_/'; }
same() {   # same <what> <expected exit code> <words...>
  local what=$1 code=$2; shift 2
  bash "$SCRIPTS/notify.sh" --dry-run "$@" </dev/null 2>/dev/null | norm > "$WORK/sh.out"; local src=${PIPESTATUS[0]}
  "$bin" notify send --dry-run "$@" </dev/null 2>/dev/null | norm > "$WORK/rs.out"; local rsc=${PIPESTATUS[0]}
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && [ "$src" = "$rsc" ]; then pass "same: $what"
  else fail "differs: $what: sh rc $src $(cat -A "$WORK/sh.out" | tr '\n' ' ' | head -c 700) | rs rc $rsc $(cat -A "$WORK/rs.out" | tr '\n' ' ' | head -c 700)"; fi
  check_eq "$what: exit code" "$code" "$src"
}

echo "-- the routing by priority and category"
same "a plain message" 0 "Title" "A message"
for p in min low default high urgent; do same "priority $p" 0 "T $p" "text" "$p"; done
for cat in alarm lock problem ok start stop info heartbeat nosuch; do same "category $cat" 0 --category "$cat" "T" "text"; done
same "category and priority" 0 --category ok "T" "text" urgent
same "an unknown priority" 0 "T" "text" loud
echo "-- the quiet hours"
export HS_QUIET_HOURS=22:00-07:00
for now in 23:30 03:10 12:00 07:00 22:00; do
  export HS_NOW_HM=$now
  same "quiet at $now, default" 0 "T" "text"
  same "quiet at $now, high" 0 "T" "text" high
  same "quiet at $now, heartbeat" 0 --category heartbeat "T" "text"
done
export HS_NOW_HM=13:30
for spec in 13:00-14:00 13:30-13:30 25:00-07:00 22:00-7:00 22:00 "" ; do
  export HS_QUIET_HOURS=$spec
  same "the window '$spec' at 13:30" 0 "T" "text"
done
unset HS_QUIET_HOURS HS_NOW_HM
printf '22:00-07:00\n' > "$WORK/state/settings/quietHours"
export HS_NOW_HM=23:00
same "the setting quietHours" 0 "T" "text"
rm -f "$WORK/state/settings/quietHours"
unset HS_NOW_HM
echo "-- the text of the body"
same "two lines" 0 "T" $'first line\nsecond line'
same "details at the end" 0 "T" $'Something failed\nDetails: journalctl -u hs-x'
same "details with a full stop" 0 "T" 'Try: hs update.'
same "a single line with a command" 0 "T" 'Run: hs rebuild'
same "markdown stays" 0 "T" $'**Bold** lead\n- item\n# heading\n> quote\n* star\n1. one'
same "backticks" 0 "T" $'has `code` here\nplain'
same "backticks alone" 0 "T" 'only `code` here'
same "angle brackets" 0 "T" $'open <share> and >\nsecond'
same "paragraphs" 0 "T" $'first\n\nsecond'
same "a trailing line break" 0 "T" $'first\n'
same "an empty message" 0 "T" ""
same "the heartbeat has no footer" 0 --category heartbeat "T" $'a\nb'
same "other endings" 0 "T" $'Done with it? Look at: hs jobs.\nSet who may use it: hs x'
echo "-- no channel, one channel, held messages"
mv "$C" "$WORK/channels.keep"; mkdir "$C"; : > "$C/.migrated"
same "no channel at all" 0 "T" "text"
rm -rf "${C:?}"; mv "$WORK/channels.keep" "$C"
printf 'a\n' > "$WORK/held/1.msg"; printf 'b\n' > "$WORK/held/2.msg"; printf 'c\n' > "$WORK/held/ignore.txt"
same "held, flush" 0 --flush
rm -f "$WORK"/held/*.msg
same "nothing held, flush" 0 --flush
echo "-- usage"
same "no words" 1
same "one word" 1 "T"
same "four words" 1 "T" "m" "high" "x"
same "--category without a value" 1 --category
same "--payload-file without a value" 1 --payload-file
same "flush with words" 1 --flush "T" "m"
echo "-- the footer and the sending"
footer=$("$bin" notify send --dry-run "T" "text" | tail -n1)
case $footer in "  _Home · "[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]" "[0-9][0-9]:[0-9][0-9]_) pass "the footer has host and time" ;; *) fail "the footer: $footer" ;; esac
out=$("$bin" notify send "T" "text" 2>&1); rc=$?
check_eq "a real send is left to the script (exit)" 75 "$rc"
check_eq "a real send prints nothing" "" "$out"
finish

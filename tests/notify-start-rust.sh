#!/usr/bin/env bash
# `hobnix notify start remove|migrate|add|set|test` and `scripts/notify-change.sh start` (`hs sys notify start`), each on its own copy of the
# same state: the answer (stdout and exit code) and what is left on disk (every file with its mode and its text) are compared byte for byte.
# The program does all of them; the script hands `add`, `set` and `test` to scripts/notify-channel.sh. The secret reaches a provider on its input
# only (a canary secret is looked for in the answer, and in the arguments and the environment of the provider).
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the reason of a failure that ends in a write that fails (a folder that cannot be written): the program says what it could not do in
#     its own words;
#   - the mark in front of a reason when `LC_ALL=C` (the script cuts one byte of the three of the mark: the program removes the mark);
#     the test runs both with LC_ALL=C.UTF-8;
#   - the reason when the script ends on an error of its own (a conf without `enabled`: `unbound variable`): the program says the channel could
#     not be written;
#   - the reason of a test message that fails with more than one line, or with an address or a long token in it: the program keeps one line with
#     the secrets of the channel taken out of it;
#   - which of several missing or invalid settings is named first (see tests/notify-plan-rust.sh).
# No lock, on either side (the lock is an item of 0.16, #1775). The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or
# off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_NOTIFY_SECOND_MIN HS_HEARTBEAT_URL HS_CHANNEL_STDIN HS_NOTIFY_CHANNEL
export HS_LANG=en HS_PLAIN=1 LC_ALL=C.UTF-8 HS_NOTIFY_NO_SUDO=1 HS_SCRIPTS=$SCRIPTS HS_NOW=1700000000
P=$WORK/prov LOG=$WORK/provider.log TEMPLATE=$WORK/template
mkdir -p "${P:?}" "$TEMPLATE"

provider() { printf '#!/usr/bin/env bash\n. "%s/lib/channel-stdin.sh"\n%s\n' "$SCRIPTS" "$2" > "$P/$1.sh"; }
provider fake 'case "$1" in
  fields) printf "host\tSMTP server\ttext\trequired\t^[a-z.]+$\ntoken\tToken\tsecret\toptional\t-\nmode\tMode\ttext\toptional\t^(a|b)$\n" ;;
  caps) echo "alarm status" ;;
  where) echo inside ;;
  check) printf "argv=%s envcanary=%s token=%s\n" "$*" "$(env | grep -c CANARY || true)" "${CH_token:-}" >> "'"$LOG"'"
    if [ "${CH_host:-}" = refused.example ]; then echo "this host is not wanted" >&2; exit 2; fi
    if [ "${CH_host:-}" = quiet.example ]; then exit 2; fi ;;
  send) printf "send %s|%s|%s|%s|cat=%s|envcanary=%s\n" "${CH_host:-}" "$2" "$3" "$4" "${CH_CATEGORY:-}" "$(env | grep -c CANARY || true)" >> "'"$LOG"'"
    if [ "${CH_host:-}" = down.example ]; then echo "502 Bad Gateway" >&2; exit 1; fi
    if [ "${CH_host:-}" = mute.example ]; then exit 1; fi ;;
esac'
provider ntfy 'case "$1" in
  fields) printf "url\tAddress\tsecret\trequired\t-\n" ;;
  caps) echo "alarm status heartbeat digest" ;;
  check) true ;;
  send) true ;;
esac'

# the state both sides start from: two channel files, the old settings of the derived channels and a heartbeat address
mkdir -p "$TEMPLATE/state/settings" "$TEMPLATE/channels" "$TEMPLATE/etc"
printf 'provider=fake\nenabled=yes\nminprio=min\nquiet=respect\ncategories=alarm,status\nhost=x.example\n' > "$TEMPLATE/channels/lan.conf"
printf 'provider=ntfy\nenabled=yes\nminprio=min\nquiet=respect\ncategories=alarm,status,digest\nurl=https://example.org/phone-secret\n' > "$TEMPLATE/channels/phone.conf"
printf 'https://ntfy.example/old-main\n' > "$TEMPLATE/state/notify-url"
printf 'https://ntfy.example/old-heartbeat\n' > "$TEMPLATE/state/heartbeat-url"
chmod 700 "$TEMPLATE/channels"; chmod 600 "$TEMPLATE/channels"/*.conf

setup() {   # setup <side> [migrated|not]: a fresh copy of the template for one side
  local dir=$WORK/$1
  rm -rf "${dir:?}"; cp -a "$TEMPLATE" "$dir"
  [ "${2:-migrated}" = not ] || : > "$dir/channels/.migrated"
  rm -f "${LOG:?}"
}
tree() {   # tree <side>: every file and folder with its mode, the text of the files
  local dir=$WORK/$1 f
  ( cd "$dir" && find . -mindepth 1 | LC_ALL=C sort | while read -r f; do
      printf '%s %s\n' "$(stat -c %a "$f")" "$f"
      [ -f "$f" ] && cat "$f"
    done )
}
runside() {   # runside <side> <stdin> <words...>
  local side=$1 input=$2; shift 2
  rm -f "${LOG:?}"   # each side has its own log
  export HS_STATE_DIR=$WORK/$side/state HS_ETC_DIR=$WORK/$side/etc HS_NOTIFY_CHANNELS_DIR=$WORK/$side/channels HS_NOTIFY_PROVIDERS=$P
  if [ "$side" = sh ]; then
    printf '%b' "$input" | bash "$SCRIPTS/notify-change.sh" start "$@" >"$WORK/$side.out" 2>/dev/null; echo $? > "$WORK/$side.rc"
  else
    printf '%b' "$input" | "$bin" notify start "$@" >"$WORK/$side.out" 2>/dev/null; echo $? > "$WORK/$side.rc"
  fi
  tree "$side" > "$WORK/$side.tree"
  grep '^send ' "$LOG" 2>/dev/null > "$WORK/$side.log" || : > "$WORK/$side.log"
}
same() {   # same <what> <exit code> <migrated|not> <stdin> <words...>
  local what=$1 code=$2 state=$3 input=$4; shift 4
  setup sh "$state"; setup rs "$state"
  runside sh "$input" "$@"; runside rs "$input" "$@"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same answer: $what"
  else fail "answer differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | tr '\n' ' ' | head -c 500) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | tr '\n' ' ' | head -c 500)"; fi
  # the folders differ in their path: the text of the files says nothing about it
  if [ "$what" != "${what#test}" ]; then
    if cmp -s "$WORK/sh.log" "$WORK/rs.log"; then pass "same message to the provider: $what"; else fail "the message differs: $what: $(diff "$WORK/sh.log" "$WORK/rs.log" | head -c 500)"; fi
  fi
  if cmp -s "$WORK/sh.tree" "$WORK/rs.tree"; then pass "same files: $what"; else fail "files differ: $what: $(diff "$WORK/sh.tree" "$WORK/rs.tree" | head -c 600)"; fi
  check_eq "$what: exit code" "$code" "$(cat "$WORK/sh.rc")"
}

echo "-- remove"
same "no confirmation" 1 migrated - remove lan
same "a wrong confirmation" 1 migrated - remove lan --confirm other
same "a confirmed remove" 0 migrated - remove lan --confirm lan
same "a confirmed remove of the last file" 0 migrated - remove phone --confirm phone
same "an unknown channel" 1 migrated - remove nosuch --confirm nosuch
same "a derived channel before the migration" 0 not - remove main --confirm main
same "the heartbeat channel clears its setting" 0 not - remove heartbeat --confirm heartbeat
same "the heartbeat as a file" 0 migrated - remove heartbeat --confirm heartbeat
echo "-- migrate"
same "migrate" 0 not - migrate
same "migrate when it is done" 0 migrated - migrate
same "migrate with a word" 1 not - migrate extra
echo "-- add, set and test"
same "add" 0 migrated - add new --provider fake --set host=a.b
same "add with a secret and options" 0 migrated 'goodtoken\n' add new --provider fake --set host=a.b --secret token --min-priority high --categories alarm
same "add before the migration" 0 not 'https://ntfy.example/t\n' add new --provider ntfy --secret url
same "add that the provider cannot take" 1 migrated - add new --provider fake --set host=BAD
same "set" 0 migrated - set lan --enabled no
same "set a text" 0 migrated - set lan --set host=c.d --quiet ignore
same "set a secret" 0 migrated 'goodtoken\n' set lan --secret token
same "set before the migration" 0 not - set main --enabled no
same "set: unknown" 1 migrated - set nosuch --enabled no
same "test" 0 migrated - test lan
same "test: unknown" 1 migrated - test nosuch
for host in down.example mute.example; do printf 'provider=fake\nenabled=yes\nminprio=min\nquiet=respect\ncategories=alarm\nhost=%s\n' "$host" > "$TEMPLATE/channels/${host%.example}.conf"; done
chmod 600 "$TEMPLATE/channels"/*.conf
same "test: the provider says why" 1 migrated - test down
same "test: the provider says nothing" 1 migrated - test mute
same "test of a derived channel" 0 not - test main
echo "-- what the settings come to"
same "add with every option" 0 migrated - add new --provider fake --set mode=a --set host=a.b --set mode=b --quiet ignore --enabled no --categories status,alarm,status
same "add a channel that carries heartbeat" 0 migrated 'https://ntfy.example/h\n' add beat --provider ntfy --secret url --categories heartbeat,digest
same "add before the migration with old channels around" 0 not - add new --provider fake --set host=a.b
same "add that the provider refuses" 1 migrated - add new --provider fake --set host=refused.example
same "add that the provider refuses without a word" 1 migrated - add new --provider fake --set host=quiet.example
same "set that the provider refuses" 1 migrated - set lan --set host=refused.example
same "set refused before the migration: the list is written all the same" 1 not - set main --set nosuch=1
same "set that empties a needed setting" 1 migrated - set lan --set host=
same "set that empties an optional setting" 0 migrated - set lan --set mode=
same "set of a heartbeat that is derived" 0 not - set heartbeat --min-priority low
same "set of a secret on a derived channel" 0 not 'https://ntfy.example/new\r\n' set main --secret url
printf 'provider=fake\nhost=x.example\nextra=1\nUpper=2\n# note\n\nenabled=yes\nminprio=low\nquiet=respect\n' > "$TEMPLATE/channels/odd.conf"
chmod 600 "$TEMPLATE/channels/odd.conf"
same "set keeps what it does not know and drops what is no key" 0 migrated - set odd --enabled no
echo "-- the checks of the plan come first"
same "no action" 1 migrated - frob x
same "no name" 1 migrated - add
same "a wrong option" 1 migrated - add new --provider fake --frob
same "a missing setting" 2 migrated - add new --provider fake --set mode=a
echo "-- the secret never leaves its input"
setup rs migrated
export HS_STATE_DIR=$WORK/rs/state HS_ETC_DIR=$WORK/rs/etc HS_NOTIFY_CHANNELS_DIR=$WORK/rs/channels HS_NOTIFY_PROVIDERS=$P
out=$(printf 'CANARY-secret-value\n' | "$bin" notify start add canary --provider fake --set host=a.b --secret token 2>&1; echo "rc=$?")
case $out in *CANARY*) fail "the canary is in the output" ;; *) pass "the canary is not in the output" ;; esac
check_eq "the start is done" "rc=0" "$(printf '%s\n' "$out" | tail -n1)"
if grep -q 'token=CANARY-secret-value' "$LOG"; then pass "the canary reached the provider on its input"; else fail "the canary did not reach the provider: $(cat "$LOG")"; fi
# the check of the plan and the check of the start: both get the secret on their input
if [ "$(grep -c '^argv=check envcanary=0 token=CANARY-secret-value$' "$LOG")" = 2 ] && [ "$(wc -l < "$LOG" | tr -d ' ')" = 2 ]; then
  pass "the canary is on the input of both checks and in no environment"; else fail "the checks: $(cat "$LOG")"; fi
rm -f "$LOG"
"$bin" notify start test canary >/dev/null 2>&1
if grep -q '^send a.b|default|.*envcanary=0$' "$LOG"; then pass "the test message carries no secret in its environment"; else fail "the send: $(cat "$LOG")"; fi
if grep -q 'argv=.*CANARY' "$LOG"; then fail "the canary is in an argument: $(cat "$LOG")"; else pass "the canary is in no argument of the provider"; fi
finish

#!/usr/bin/env bash
# `hobnix notify plan add|set|remove|test|migrate` (hobnix_core::ops::notify::plan) and `scripts/notify-change.sh plan` (`hs sys notify plan`)
# side by side, over the same channel files and fake providers. The contract is stdout and the exit code, byte for byte. The secret is the first line
# of stdin on both sides. A second part runs the program alone with a canary secret and looks at every call of the provider: the canary must reach
# the provider on its input, and never be in its arguments, its environment or the output of the plan.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the reason when the `check` of a provider refuses settings that hold a secret: the script puts the error output of the provider in it, the
#     program keeps no error output of a program that is given a secret (it could repeat it) and says "The settings are not usable." (the code is
#     compared, and the exact reason when no secret is among the settings);
#   - which of several missing or invalid settings is named first (the script walks an associative array of bash, the program the order of the
#     fields);
#   - the usage text on stderr when the first word is neither plan nor start (both exit 1).
# No lock and no write: a plan only reads. The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off
# Linux the test is skipped (77).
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
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_NOTIFY_NO_SUDO=1 HS_SCRIPTS=$SCRIPTS
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_NOTIFY_CHANNELS_DIR=$WORK/channels HS_NOTIFY_PROVIDERS=$WORK/prov
C=$WORK/channels P=$WORK/prov LOG=$WORK/provider.log
mkdir -p "$WORK/state/settings" "$WORK/etc" "${C:?}" "${P:?}"

provider() { printf '#!/usr/bin/env bash\n. "%s/lib/channel-stdin.sh"\n%s\n' "$SCRIPTS" "$2" > "$P/$1.sh"; }
# a provider with a text, a secret and a pattern; its check says no to two values and logs what it was given (the count of the canary in `env`,
# the arguments and the token that arrived)
provider fake 'case "$1" in
  fields) printf "host\tSMTP server\ttext\trequired\t^[a-z.]+$\ntoken\tToken\tsecret\toptional\t-\nmode\tMode\ttext\toptional\t^(a|b)$\n" ;;
  caps) echo "alarm status" ;;
  where) echo inside ;;
  check)
    printf "argv=%s envcanary=%s token=%s\n" "$*" "$(env | grep -c CANARY || true)" "${CH_token:-}" >> "'"$LOG"'"
    [ "${CH_host:-}" != bad.host ] || { echo "that host is no host" >&2; exit 2; }
    [ "${CH_token:-}" != badtoken ] || { echo "that token is no token" >&2; exit 2; } ;;
esac'
provider nofields 'case "$1" in fields) ;; caps) echo "alarm" ;; esac'
provider onlysecret 'case "$1" in
  fields) printf "url\tAddress\tsecret\trequired\t^https?://[^ ]+$\n" ;;
  caps) echo "alarm status heartbeat digest" ;;
  check) true ;;
esac'

conf() { printf '%b' "$2" > "$C/$1.conf"; }
conf lan 'provider=fake\nhost=x.example\n'
conf phone 'provider=onlysecret\nurl=https://example.org/topic-secret\n'

same() {   # same <what> <exit code> <stdin text or -> <words...>
  local what=$1 code=$2 input=$3; shift 3
  if [ "$input" = - ]; then
    bash "$SCRIPTS/notify-change.sh" plan "$@" </dev/null >"$WORK/sh.out" 2>/dev/null; echo $? > "$WORK/sh.rc"
    "$bin" notify plan "$@" </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err"; echo $? > "$WORK/rs.rc"
  else
    printf '%b' "$input" | bash "$SCRIPTS/notify-change.sh" plan "$@" >"$WORK/sh.out" 2>/dev/null; echo $? > "$WORK/sh.rc"
    printf '%b' "$input" | "$bin" notify plan "$@" >"$WORK/rs.out" 2>"$WORK/rs.err"; echo $? > "$WORK/rs.rc"
  fi
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | tr '\n' ' ' | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | tr '\n' ' ' | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$what: exit code" "$code" "$(cat "$WORK/sh.rc")"
}
same_code() {   # like same, but only the status and the code line of a refusal (the reason differs: see the header)
  local what=$1 code=$2 input=$3; shift 3
  printf '%b' "$input" | bash "$SCRIPTS/notify-change.sh" plan "$@" 2>/dev/null | grep -aE '^(status|code)' > "$WORK/sh.out"
  printf '%b' "$input" | "$bin" notify plan "$@" 2>/dev/null | grep -aE '^(status|code)' > "$WORK/rs.out"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same code: $what"; else fail "code differs: $what: sh $(tr '\n' ' ' < "$WORK/sh.out") | rs $(tr '\n' ' ' < "$WORK/rs.out")"; fi
  check_eq "$what: lines" "$code" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}

echo "-- the checks of the words"
same "no action" 1 - frob x
same "no name" 1 - add
same "no name for set" 1 - set
same "an upper case name" 1 - add Lan --provider fake
same "a name of 32 characters" 1 - add "a$(printf 'b%.0s' $(seq 31))" --provider fake
same "set --provider" 1 - set lan --provider fake
same "--provider without a value" 1 - add new --provider
same "--min-priority without a value" 1 - add new --min-priority
same "a wrong priority" 1 - add new --provider fake --min-priority loud
same "a wrong quiet rule" 1 - add new --provider fake --quiet loud
same "a wrong enabled" 1 - add new --provider fake --enabled maybe
same "a wrong class" 1 - add new --provider fake --categories alarm,loud
same "--set without =" 1 - add new --provider fake --set host
same "--secret without a name" 1 - add new --provider fake --secret
same "two secrets" 1 - add new --provider fake --secret token --secret token
same "options on remove" 1 - remove lan --enabled yes
same "options on test" 1 - test lan --set host=x
same "options on migrate" 1 - migrate --quiet ignore
same "migrate with a word" 1 - migrate extra
same "an unknown option" 1 - add new --provider fake --frob
same "--confirm without a value" 1 - remove lan --confirm

echo "-- add"
same "no provider" 2 - add new
same "the name is taken" 1 - add lan --provider fake
same "an unknown provider" 1 - add new --provider nosuch
same "a provider without fields" 1 - add new --provider nofields
same "an unknown text setting" 1 - add new --provider fake --set frob=1
same "a secret that is a text" 1 - add new --provider fake --secret host
same "a multi-line value" 1 - add new --provider fake --set $'host=a\nb'
same "a value with a tab" 1 - add new --provider fake --set $'host=a\tb'
same "a value that does not fit its pattern" 1 - add new --provider fake --set host=BAD
same "a mode that does not fit" 1 - add new --provider fake --set host=a.b --set mode=c
same "a class the provider cannot carry" 1 - add new --provider fake --set host=a.b --categories digest
same "the first class that cannot be carried" 1 - add new --provider fake --set host=a.b --categories status,digest,heartbeat
same "a required setting is missing" 2 - add new --provider fake --set mode=a
same "a secret without a line" 2 - add new --provider onlysecret --secret url
same "a secret with an empty line" 2 '\n' add new --provider onlysecret --secret url
same "a secret that does not fit" 1 'ftp://x\n' add new --provider onlysecret --secret url
same "the provider refuses a text" 1 - add new --provider fake --set host=bad.host
same_code "the provider refuses with a secret among the settings" 2 'badtoken\n' add new --provider fake --set host=a.b --secret token
same "an add with a text" 0 - add new --provider fake --set host=a.b
same "an add with options" 0 - add new --provider fake --set host=a.b --set mode=b --min-priority high --quiet ignore --enabled no --categories alarm,status
same "an add with a secret" 0 'https://example.org/t\n' add new --provider onlysecret --secret url --categories heartbeat
same "an add with a secret and CR LF" 0 'https://example.org/t\r\n' add new --provider onlysecret --secret url
same "an add with the secret only on the first line" 0 'https://example.org/t\nsecond\n' add new --provider onlysecret --secret url

echo "-- set, remove, test, migrate"
same "set: unknown channel" 1 - set nosuch --enabled no
same "set: nothing" 0 - set lan
same "set: every option" 0 - set lan --enabled yes --min-priority low --quiet respect --categories alarm
same "set: switch off" 0 - set lan --enabled no
same "set: a text" 0 - set lan --set host=c.d --set mode=a
same "set: a secret" 0 'goodtoken\n' set lan --secret token
same "set: a text and a secret" 0 'tok\n' set lan --set host=c.d --secret token --enabled no
same "set: the provider's pattern" 1 - set lan --set host=BAD
same "remove" 0 - remove lan
same "remove: unknown" 1 - remove nosuch
same "remove with --confirm" 0 - remove lan --confirm lan
same "test" 0 - test phone
same "test: unknown" 1 - test nosuch
same "migrate" 0 - migrate

echo "-- the secret never leaves its input"
rm -f "${LOG:?}"
out=$(printf 'CANARY-secret-value\n' | "$bin" notify plan add new --provider fake --set host=a.b --secret token --enabled yes 2>&1; echo "rc=$?")
case $out in *CANARY*) fail "the canary is in the output of the plan" ;; *) pass "the canary is not in the output of the plan" ;; esac
check_eq "the plan is allowed" "rc=0" "$(printf '%s\n' "$out" | tail -n1)"
check_eq "the provider's check ran once" "1" "$(wc -l < "$LOG" | tr -d ' ')"
if grep -q 'token=CANARY-secret-value' "$LOG"; then pass "the canary reached the provider on its input"; else fail "the canary did not reach the provider: $(cat "$LOG")"; fi
if grep -q 'envcanary=0' "$LOG"; then pass "the canary is not in the environment of the provider"; else fail "the canary is in the environment of the provider: $(cat "$LOG")"; fi
case $(cat "$LOG") in argv=check\ envcanary*) pass "the provider got no argument but check" ;; *) fail "the arguments of the provider: $(cat "$LOG")" ;; esac
finish

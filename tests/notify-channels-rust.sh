#!/usr/bin/env bash
# hs sys notify channels and hs sys notify channel <name>: the Rust operations (rust:notify, hobnix_core::ops "notify channels" and "notify
# channel") and scripts/notify-channel.sh --list and --show side by side, over the same channel folder, settings and providers (the real ones and
# fake ones). The contract of the rows is stdout and the exit code: both must be the same, byte for byte. The program hands a channel's
# settings to its provider on stdin (scripts/lib/channel-stdin.sh), the script in the environment: the answers must not differ.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the order of names when the locale sorts differently from the bytes (the test runs with LC_ALL=C);
#   - a channel name with a / (the script reads a file outside the folder; the program knows no such channel);
#   - a provider name that is not [a-z][a-z0-9-]* (the script runs whatever file the name points to; the program runs none);
#   - a provider that runs longer than the limit (HS_NOTIFY_TIMEOUT), and what a provider writes to the error output;
#   - the message for an unknown channel (on the error output, exit code 1 in both);
#   - a caller that cannot read the channel folder (the script asks sudo), and files that cannot be read as root;
#   - text that is not UTF-8.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_PROVIDERS HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_NOTIFY_SECOND_MIN HS_HEARTBEAT_URL HS_CHANNEL_STDIN
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_NOTIFY_NO_SUDO=1 HS_SCRIPTS=$SCRIPTS
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_NOTIFY_CHANNELS_DIR=$WORK/channels
S=$WORK/state C=$WORK/channels P=$WORK/prov
mkdir -p "$S/settings" "$WORK/etc" "$C" "$P"

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 60 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
}
list() {   # list <what> <lines>
  answer sh bash "$SCRIPTS/notify-channel.sh" --list
  answer rs "$bin" notify --list
  same_answer "list: $1"
  check_eq "list: $1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
show() {   # show <name> <exit code>: the same lines and the same exit code
  answer sh bash "$SCRIPTS/notify-channel.sh" --show "$1"
  answer rs "$bin" notify --show "$1"
  same_answer "show $1"
  check_eq "show $1: exit code" "$2" "$(cat "$WORK/sh.rc")"
}
conf() { printf '%b' "$2" > "$C/$1.conf"; }
reset() { rm -rf "${C:?}" "${S:?}/settings" "${S:?}/notify-url" "${S:?}/heartbeat-url" "${WORK:?}/etc"; mkdir -p "$C" "$S/settings" "$WORK/etc"; }
no_confs() { rm -rf "${C:?}"/*.conf; }
no_providers() { rm -f "${P:?}"/*.sh; }
provider() { printf '#!/usr/bin/env bash\n. "%s/lib/channel-stdin.sh"\n%s\n' "$SCRIPTS" "$2" > "$P/$1.sh"; }
# a fake provider that reports from its settings: secret token, where, a check that needs the token
FAKE='case "$1" in
  fields) printf "token\tToken\tsecret\trequired\t-\nroom\tRoom\ttext\toptional\t-\n" ;;
  caps) echo "alarm status" ;;
  check) [ -n "${CH_token:-}" ] || { echo "no token" >&2; exit 2; } ;;
  where) echo "${CH_room:-inside}" ;;
esac'

echo "-- the real providers"
reset
list "no channel" 0
conf main 'provider=ntfy\nenabled=yes\nminprio=low\nquiet=respect\ncategories=alarm,status\nurl=https://ntfy.example.org/topic-secret-abc\n'
conf lan 'provider=ntfy\nurl=http://192.168.1.5/t\n'
conf mail 'provider=email\nhost=smtp.example.org\nuser=me\npassword=pw-secret\nfrom=a@example.org\nto=c@example.org\ncategories=alarm,digest\n'
conf badmail 'provider=email\nhost=smtp.example.org\n'
conf hook 'provider=matrix\nurl=https://hook.example.org/x\n'
list "ntfy, email and matrix channels" 5
for n in main lan mail badmail hook; do show "$n" 0; done
check_eq "no secret in the lines of the program" "0" "$( { "$bin" notify --list; "$bin" notify --show main; "$bin" notify --show mail; } | grep -c 'secret\|pw-' || true)"

echo "-- results of the last send"
printf 'main\t1700000000\tok\t\nmail\t1700000100\tfailed\tHTTP 429\nlan\t1700000200\tok\n' > "$C/.results"
list "last sends, one without a reason, one with no line" 5
printf 'main\t1\tok\tfirst\nmain\t2\tfailed\tsecond\nshort\n' > "$C/.results"
list "a channel twice in the results prints both lines" 6
rm -f "$C/.results"

echo "-- fake providers"
no_providers; export HS_NOTIFY_PROVIDERS=$P
provider fake "$FAKE"
reset
conf one 'provider=fake\ntoken=abc\nroom=outside\n'
conf two 'provider=fake\nroom=elsewhere\n'
conf three 'provider=fake\ntoken=\nroom=outside\ncategories=status\n'
list "a provider that says outside, one that fails its check, an empty secret" 3
for n in one two three; do show "$n" 0; done
conf one 'provider=fake\ntoken=abc\n# a comment\n\nname=other\nstray line\n1bad=x\nBad=y\nenabled=no\nminprio=\nquiet=ignore\nroom=outside'
list "comments, empty lines, a name line, a line without =, bad keys, an empty value, no final newline" 3
show one 0
conf one 'provider=\nenabled=\nquiet=\ncategories=\ntoken=x\n'
show one 0
conf one 'provider=nothing-here\ntoken=x\n'
list "a provider that is not there" 3
show one 0
conf one 'provider=fake\ntoken=a=b=c\nroom=has spaces\n'
show one 0
no_confs; mkdir -p "$C/folder.conf"
conf ok 'provider=fake\ntoken=1\n'
list "a folder called x.conf is no channel" 1
rmdir "$C/folder.conf"

echo "-- channels derived from the old settings"
reset; no_providers; unset HS_NOTIFY_PROVIDERS
printf 'https://ntfy.example.org/main-topic\n' > "$S/notify-url"
list "main derived from notify-url" 1
show main 0
show second 1
printf 'https://ntfy.example.org/second\n' > "$S/settings/notifyUrlSecond"
list "second derived too, minimum priority high" 2
show second 0
printf 'urgent\n' > "$S/settings/notifySecondMinPriority"
show second 0
printf 'https://ntfy.example.org/beat\n' > "$S/heartbeat-url"
list "the heartbeat" 3
show heartbeat 0
: > "$C/.migrated"
list "migrated: main and second are not derived any more, the heartbeat is" 1
conf main 'provider=ntfy\nurl=@setting:notifyUrl\nminprio=@setting:notifySecondMinPriority\n'
list "a channel file that points at a setting" 2
show main 0
rm -f "$C/.migrated" "$C/main.conf" "$S/settings/notifyUrlSecond" "$S/settings/notifySecondMinPriority" "$S/heartbeat-url" "$S/notify-url"
printf 'https://old.example.org/t\n' > "$WORK/etc/notify-url"
list "main from the old file in /etc/hs" 1
rm -f "$WORK/etc/notify-url"
printf 'https://ntfy.example.org/main-topic\n' > "$S/notify-url"
answer sh env HS_NOTIFY_URL=https://knob.example.org/k bash "$SCRIPTS/notify-channel.sh" --list
answer rs env HS_NOTIFY_URL=https://knob.example.org/k "$bin" notify --list
same_answer "the test knob HS_NOTIFY_URL wins"
answer sh env HS_NOTIFY_URL= bash "$SCRIPTS/notify-channel.sh" --list
answer rs env HS_NOTIFY_URL= "$bin" notify --list
same_answer "an empty HS_NOTIFY_URL means not set, also when the file has a value"
check_eq "that gives no line" "0" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
rm -f "$S/notify-url"
conf odd 'provider=ntfy\nurl=@setting:../x\nminprio=@setting:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n'
printf 'from-file\n' > "$S/settings/language"
conf odd2 'provider=ntfy\nurl=@setting:language\n'
list "settings that are no names, and one that is" 2
show odd 0
show odd2 0

echo "-- unknown channels"
show nothing 1
show "" 1
show main 1

echo "-- through the dispatcher"
reset
conf main 'provider=ntfy\nurl=https://ntfy.example.org/t\n'
answer sh bash "$SCRIPTS/notify-channel.sh" --list
for caller in web ui timer test; do
  answer rs env HOBNIX_BIN="$bin" HS_CALLER="$caller" bash "$SCRIPTS/lib/hs.sh" sys notify channels
  same_answer "hs sys notify channels with the program (HS_CALLER=$caller)"
done
answer sh bash "$SCRIPTS/notify-channel.sh" --show main
answer rs env HOBNIX_BIN="$bin" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys notify channel main
same_answer "hs sys notify channel main with the program"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys notify channels
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys notify channel main
check_eq "the rows run hobnix notify --list and --show main" $'notify --list\nnotify --show main' "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/notify-channel.sh" --list
  answer fallback env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys notify channels
  cp "$WORK/fallback.out" "$WORK/rs.out"; cp "$WORK/fallback.rc" "$WORK/rs.rc"
  same_answer "hs sys notify channels without the program runs notify-channel.sh"
fi
finish

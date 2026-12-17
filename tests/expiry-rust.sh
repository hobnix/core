#!/usr/bin/env bash
# hs sys expiry list: the Rust operation (rust:expiry, hobnix_core::ops "expiry list") and scripts/expiry.sh --list side by side, over the same
# list file and the same pretended day (HS_EXPIRY_TODAY). The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - an HS_EXPIRY_TODAY that is no date (the script ends in an arithmetic error after it printed nothing or part of the list; the program
#     exits 1 and prints nothing);
#   - text that is not UTF-8 in the list (the program shows U+FFFD);
#   - the real date (`date +%F`): the program asks the same `date`, so only the pretended day is compared;
#   - a list file that cannot be read (-r is true for root, so the case needs another user);
#   - words after --list (the row has none).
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
STATE=$WORK/state; mkdir -p "$STATE"

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <lines> [today]: the list file is $STATE/expiry; both give this many lines
  local today=${3:-2026-10-11}
  answer sh env HS_STATE_DIR="$STATE" HS_EXPIRY_TODAY="$today" bash "$SCRIPTS/expiry.sh" --list
  answer rs env HS_STATE_DIR="$STATE" HS_EXPIRY_TODAY="$today" "$bin" expiry --list
  same_answer "$1"
  check_eq "$1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}

echo "-- shell and Rust give the same lines"
rm -f "$STATE/expiry"
compare "no list file" 0
: > "$STATE/expiry"
compare "an empty list file" 0

printf 'dc1 certificate\t2028-09-01\ths recipe domain, then replace the certificate\ndomain\t2026-11-30\t\ncloudflare-token\t2026-10-25\tmake a new tunnel token\noffsite\t2026-10-15\tnew B2 key\nold\t2026-10-01\tpay\n' > "$STATE/expiry"
compare "the list of tests/expiry.sh" 5
for day in 2026-10-31 2026-10-30 2026-10-08 2026-10-15 2026-10-16 2026-09-30; do
  compare "the same list on $day" 5 "$day"
done

printf 'bad\t2026-13-45\tx\nwords\ttomorrow\t\nshort\t2026-1-1\t\nlong\t2026-010-11\t\nnodate\nempty-date\t\thow\nspace\t 2026-10-11\t\ntrail\t2026-10-11 \t\n' > "$STATE/expiry"
compare "dates that are not dates" 8

printf 'leap\t2028-02-29\t\nnotleap\t2026-02-29\t\n1900\t1900-02-29\t\n2000\t2000-02-29\t\nyear0\t0000-01-01\t\nlast\t9999-12-31\t\nprev\t1969-12-31\t\nepoch\t1970-01-01\t\nmonth30\t2026-04-31\t\nmonth0\t2026-00-10\t\nday0\t2026-10-00\t\n' > "$STATE/expiry"
compare "calendar edges" 11

printf '# comment\t2026-12-01\t\n#\n\t2026-12-01\tlead\n\t\tlead2\t2026-12-01\thow\n\n\t\nrun\t\t2026-12-01\nmany\t2026-12-01\ta\tb\t\tc\t\t\ntrailing\t2026-12-01\thow\t\t\n' > "$STATE/expiry"
compare "tabs, comments and empty lines as read -r splits them" 5

printf 'back\\slash\t2026-12-01\ta\\tb \\ c\n' > "$STATE/expiry"
compare "backslashes are kept" 1

printf 'first\t2026-12-01\tx\nlast\t2026-12-01\tno newline' > "$STATE/expiry"
compare "a last line without a newline is not read" 1

printf 'a\t2026-12-01\tx\r\nb\t2026-12-01\ty z\n' > "$STATE/expiry"
compare "a carriage return stays in the text" 2

echo "-- through the dispatcher"
printf 'domain\t2026-11-30\tx\n' > "$STATE/expiry"
answer sh env HS_STATE_DIR="$STATE" HS_EXPIRY_TODAY=2026-10-11 bash "$SCRIPTS/expiry.sh" --list
for caller in web ui timer test; do
  answer rs env HOBNIX_BIN="$bin" HS_CALLER="$caller" HS_STATE_DIR="$STATE" HS_EXPIRY_TODAY=2026-10-11 bash "$SCRIPTS/lib/hs.sh" sys expiry list
  same_answer "hs sys expiry list with the program (HS_CALLER=$caller)"
done
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys expiry list
check_eq "the row runs hobnix expiry --list" "expiry --list" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer fallback env HS_CALLER=test HS_STATE_DIR="$STATE" HS_EXPIRY_TODAY=2026-10-11 bash "$SCRIPTS/lib/hs.sh" sys expiry list
  cp "$WORK/fallback.out" "$WORK/rs.out"; cp "$WORK/fallback.rc" "$WORK/rs.rc"
  same_answer "hs sys expiry list without the program runs expiry.sh"
fi
finish

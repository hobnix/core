#!/usr/bin/env bash
# hs sys health acks: the Rust operation (rust:health, hobnix_core::ops "health acks") and scripts/health-ack.sh list-acks side by side, over the
# same list file (HS_ACK_FILE). The contract of the row is stdout and the exit code: both must be the same, byte for byte. The list is written
# with times far in the past and the future, because both read the real clock.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the clock itself (an end time within a second of now);
#   - a time with more than 38 digits (awk counts it as a number that is not past, the program as one it cannot read: both list it);
#   - words after list-acks (the row has none), and the table for a terminal (the row runs without one);
#   - a list file that cannot be read (-r is true for root, so the case needs another user);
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_ACK_FILE=$WORK/health-ack

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <lines>
  answer sh bash "$SCRIPTS/health-ack.sh" list-acks
  answer rs "$bin" health list-acks
  same_answer "$1"
  check_eq "$1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
FUTURE=4102444800   # 2100-01-01

echo "-- shell and Rust give the same lines"
rm -f "$HS_ACK_FILE"
compare "no file" 0
: > "$HS_ACK_FILE"
compare "an empty file" 0
printf 'disk:sda:smart\t1700000000\t-\troot\tdisk swapped\nbackup:stale\t1700000100\t%s\tanna\tuntil 2100\n' "$FUTURE" > "$HS_ACK_FILE"
compare "two acknowledgements" 2
printf 'ended\t1\t100\tme\tn\nlater\t1\t%s\tme\tn\nforever\t1\t-\tme\tn\nnot-a-number\t1\t12x\tme\tn\nspace\t1\t 5\tme\tn\nzero\t1\t0\tme\tn\n' "$FUTURE" > "$HS_ACK_FILE"
compare "a time that is past is not listed; one that is not a plain number is" 4
printf 'old\t1700000000\nonly-id\ntwo\t5\t\t\t\n\ttab-first\t2\n\n   \nlast\t1\t2\t3\t4\t5\t6\n' > "$HS_ACK_FILE"
compare "older rows with two columns, empty columns, no id, empty lines, more columns than five" 4
printf 'a\t1\t-\twho\tnote' > "$HS_ACK_FILE"
compare "no newline at the end" 1
printf 'cr\t1\t-\twho\tnote\r\n' > "$HS_ACK_FILE"
compare "a carriage return stays in the last column" 1
printf 'dup\t1\t-\ta\tn\ndup\t2\t-\tb\tm\n' > "$HS_ACK_FILE"
compare "an id twice is listed twice" 2
printf 'big\t1\t99999999999999999999\tme\tn\nhuge\t1\t%s\tme\tn\n' "$(printf '9%.0s' $(seq 1 45))" > "$HS_ACK_FILE"
compare "a very large time" 2

echo "-- through the dispatcher"
printf 'x\t1\t%s\tme\tn\n' "$FUTURE" > "$HS_ACK_FILE"
answer sh bash "$SCRIPTS/health-ack.sh" list-acks
for caller in web ui timer test; do
  answer rs env HOBNIX_BIN="$bin" HS_CALLER="$caller" bash "$SCRIPTS/lib/hs.sh" sys health acks
  same_answer "hs sys health acks with the program (HS_CALLER=$caller)"
done
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys health acks
check_eq "the row runs hobnix health list-acks" "health list-acks" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer fallback env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys health acks
  cp "$WORK/fallback.out" "$WORK/rs.out"; cp "$WORK/fallback.rc" "$WORK/rs.rc"
  same_answer "hs sys health acks without the program runs health-ack.sh"
fi
finish

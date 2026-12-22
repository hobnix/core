#!/usr/bin/env bash
# `hobnix expiry plan|start add|remove` (hobnix_core::ops::expiry) and `scripts/expiry-change.sh` (`hs sys expiry plan|start`) side by side: the same
# words, each side on a copy of the same list. The contract is stdout, the exit code and the list after a start (its lines and its mode), byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the usage text on stderr when the first word is neither plan nor start (both exit 1);
#   - the reason of a start that fails on the write (the script prints the last line of expiry.sh, a message of the shell tools);
#   - a name that awk reads as a number ("007" equals "7" in `$1 != n` there, the program compares text);
#   - a date that GNU date takes beyond the calendar form (the form is checked first, then the calendar by both).
# Two writers at the same moment can lose an entry in both (no lock, a decision of the orchestrator for 0.15).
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_EXPIRY HS_JOB_ID
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_CALLER=test HS_SCRIPTS=$SCRIPTS HS_EXPIRY_TODAY=2026-10-11
INITIAL=$'web\t2027-01-01\told hint\n# note\tx\ndb\t2026-12-01\t\nlast\t2026-11-11\tno newline'

fresh() {   # fresh <text>: the same list on both sides
  rm -rf "${WORK:?}/rs" "${WORK:?}/sh"; mkdir -p "$WORK/rs" "$WORK/sh"
  if [ -n "${1+x}" ]; then printf '%s' "$1" | tee "$WORK/rs/expiry" > "$WORK/sh/expiry"; chmod 600 "$WORK/rs/expiry" "$WORK/sh/expiry"; fi
}
same() {   # same <what> <exit code> <words...>
  local what=$1 code=$2; shift 2
  HS_STATE_DIR=$WORK/sh bash "$SCRIPTS/expiry-change.sh" "$@" </dev/null >"$WORK/sh.out" 2>/dev/null; echo $? > "$WORK/sh.rc"
  HS_STATE_DIR=$WORK/rs "$bin" expiry "$@" </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err"; echo $? > "$WORK/rs.rc"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | tr '\n' ' ' | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | tr '\n' ' ' | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$what: exit code" "$code" "$(cat "$WORK/sh.rc")"
  if [ -f "$WORK/sh/expiry" ] || [ -f "$WORK/rs/expiry" ]; then
    if cmp -s "$WORK/sh/expiry" "$WORK/rs/expiry" && [ "$(stat -c %a "$WORK/sh/expiry")" = "$(stat -c %a "$WORK/rs/expiry")" ]; then pass "same list: $what"
    else fail "list differs: $what: sh $(cat -A "$WORK/sh/expiry" | tr '\n' ' ' | head -c 600) | rs $(cat -A "$WORK/rs/expiry" | tr '\n' ' ' | head -c 600)"; fi
  fi
}

echo "-- the checks of the words"
fresh "$INITIAL"
same "no action" 1 plan
same "unknown action" 1 plan frob x
same "no name" 1 plan add
same "name with a slash" 1 plan add "a/b" --date 2027-01-01
same "name too long" 1 plan add "$(printf 'a%.0s' $(seq 62))" --date 2027-01-01
same "name that starts with a space" 1 start add " x" --date 2027-01-01
same "no date" 2 plan add web
same "the date has no value" 1 plan add web --date
same "the hint has no value" 1 plan add web --date 2027-01-01 --renew
same "an unknown option" 1 plan add web --date 2027-01-01 --frob x
same "a date that is not a date" 1 plan add web --date 2027-02-30
same "a date in the wrong form" 1 plan add web --date 27-1-1
same "an empty date" 2 plan add web --date ""
same "a hint with a tab" 1 plan add web --date 2027-01-01 --renew $'a\tb'
same "a hint of 121 characters" 1 plan add web --date 2027-01-01 --renew "$(printf 'x%.0s' $(seq 121))"
same "remove with extra words" 1 plan remove web extra
same "remove an unknown entry" 1 plan remove nope
same "start remove an unknown entry" 1 start remove nope

echo "-- the plans"
same "add a new entry" 0 plan add fresh --date 2027-05-05
same "add with a hint" 0 plan add fresh --date 2027-05-05 --renew "run the renewal"
same "add over an old entry" 0 plan add web --date 2027-05-05 --renew new
same "the options twice: the last counts" 0 plan add fresh --date 2027-05-05 --date 2027-06-06 --renew a --renew b
same "a name with the allowed signs" 0 plan add "Domain controller (dc1).cert-2_x" --date 2027-05-05
same "remove" 0 plan remove web
same "remove a last line without a newline: it is no entry" 1 plan remove last

echo "-- the starts"
fresh "$INITIAL"
same "add a new entry" 0 start add fresh --date 2027-05-05 --renew "run it"
same "add over an old entry" 0 start add web --date 2028-05-05
same "add without a hint" 0 start add plain --date 2027-07-07
same "remove" 0 start remove db
same "remove the line that had no newline once a start rewrote the list" 0 start remove last
same "remove what is gone now" 1 start remove db
fresh
same "add to a list that is not there" 0 start add first --date 2027-01-02 --renew x
fresh ""
same "add to an empty list" 0 start add first --date 2027-01-02
same "remove what was just added to the empty list" 0 start remove first
same "remove from the list that is empty again" 1 start remove first
finish

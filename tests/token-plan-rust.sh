#!/usr/bin/env bash
# hs sys token plan: the Rust plan (rust:token, hobnix_core::ops "token plan") and token-change.sh side by side on the same token file. The
# contract of the row is stdout and the exit code: both must be the same byte for byte, the refusals with their codes included. Every shape the
# program does not take (a missing name or value, an unknown option or action, another verb) is handed to the script: those are compared too.
# `start` stays on the script; the last check shows it. The script calls `hobnix token-store` for the store: both sides use the same binary.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, or off Linux, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_LOG HS_CALLER
export HOBNIX_BIN=$bin HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_STATE_DIR=$WORK/state HS_TOKEN_FILE=$WORK/tokens.json HS_ADMIN_USER_FILE=$WORK/admin-user HS_MACHINE_FILE=$WORK/machine.toml HS_SCRIPTS=$SCRIPTS
mkdir -p "$WORK/state"; echo adminuser > "$WORK/admin-user"; printf 'hostName = "h"\n' > "$WORK/machine.toml"
for row in "t1 adminuser local admin 30" "dash anna domain viewer 5" "ci anna domain app-manager 90" "bobs bob domain viewer 1"; do
  read -r name owner realm role days <<<"$row"
  "$bin" token-store create --name "$name" --owner "$owner" --realm "$realm" --role "$role" --days "$days" >/dev/null 2>&1 || fail "could not make $name"
done

answer() {   # answer <side> <command...>
  local side=$1 rc=0; shift
  timeout 30 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
both() {   # both <what> <words...>: token-change.sh and the program, the same words
  local what=$1; shift
  answer sh bash "$SCRIPTS/token-change.sh" "$@"
  answer rs "$bin" token "$@"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}

echo "-- create"
both "a plan by a person of the domain" plan create newtok --by anna --cap admin
both "a plan by the local admin" plan create newtok --by adminuser --cap admin
both "a role and days" plan create newtok --role app-manager --days 30 --by anna --cap admin
both "the role the person has" plan create newtok --role viewer --by anna --cap viewer
both "a role above the cap" plan create newtok --role admin --by anna --cap viewer
both "an app-manager under a viewer" plan create newtok --role app-manager --by anna --cap viewer
both "an unknown role" plan create newtok --role boss --by anna --cap admin
both "an empty role" plan create newtok --role "" --by anna --cap admin
both "a name that is taken by the same owner" plan create dash --by anna --cap admin
both "a name that another owner has" plan create bobs --by anna --cap admin
both "an empty name" plan create "" --by anna --cap admin
both "a name with a space" plan create "new tok" --by anna --cap admin
both "a name that is too long" plan create "$(printf 'a%.0s' $(seq 1 80))" --by anna --cap admin
both "1 day" plan create newtok --days 1 --by anna --cap admin
both "365 days" plan create newtok --days 365 --by anna --cap admin
both "0 days" plan create newtok --days 0 --by anna --cap admin
both "366 days" plan create newtok --days 366 --by anna --cap admin
both "007 days" plan create newtok --days 007 --by anna --cap admin
both "a huge number of days" plan create newtok --days 99999999999999999999999 --by anna --cap admin
both "days that are a word" plan create newtok --days abc --by anna --cap admin
both "empty days" plan create newtok --days "" --by anna --cap admin
both "negative days" plan create newtok --days -5 --by anna --cap admin
both "days with a space" plan create newtok --days "1 2" --by anna --cap admin
both "an owner that is not good" plan create newtok --by "an na" --cap admin
both "the last of a repeated option" plan create newtok --days 5 --days 9 --by anna --cap admin
both "with --confirm" plan create newtok --by anna --cap admin --confirm newtok
echo "-- who asks"
both "nobody asks" plan create newtok
both "no role of who asks" plan create newtok --by anna
both "no person who asks" plan create newtok --cap admin
both "an empty person" plan create newtok --by "" --cap admin
both "an unknown role of who asks" plan create newtok --by anna --cap boss
both "bad days before no caller" plan create newtok --days x
echo "-- revoke"
both "revoke one's own token" plan revoke dash --by anna --cap viewer
both "revoke as the admin the token of another" plan revoke dash --by adminuser --cap admin
both "revoke as an admin of the domain" plan revoke dash --by carol --cap admin
both "revoke the token of another" plan revoke dash --by bob --cap app-manager
both "revoke a token that is not there" plan revoke gone --by anna --cap admin
both "revoke with the days of a create" plan revoke dash --days 7 --role admin --by anna --cap viewer
both "revoke with bad days" plan revoke dash --days x --by anna --cap viewer
both "revoke with --confirm" plan revoke dash --by anna --cap viewer --confirm dash
echo "-- what the program hands to the script"
both "no name" plan create
both "no action" plan
both "an unknown action" plan frobnicate dash --by anna --cap admin
both "an option without a value" plan create newtok --by anna --cap
both "an unknown option" plan create newtok --evil x --by anna --cap admin
both "a loose word" plan create newtok x --by anna --cap admin
both "an unknown verb" frobnicate create newtok
# a start makes a token, so it can only be run once: it is the script's, and it did its work
answer rs "$bin" token start create handed --by anna --cap admin
check_eq "start create (the script's): done" "status	done" "$(head -n1 "$WORK/rs.out")"
check_eq "and it made the token" 1 "$("$bin" token-store list | grep -c "handed")"

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys token plan create newtok --by anna --cap admin
check_eq "the plan row runs hobnix token plan" "token plan create newtok --by anna --cap admin" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
finish

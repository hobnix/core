#!/usr/bin/env bash
# hs sys token list: the Rust way (rust:token-store, `hobnix token-store sys-list`) and token.sh --list side by side on the same token file.
# The contract of the row is stdout and the exit code: both must be the same byte for byte, also for the words the script reads loosely (a
# missing or empty --owner value lists everyone, any other word after the list is ignored).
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
export HOBNIX_BIN=$bin HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_STATE_DIR=$WORK/state HS_TOKEN_FILE=$WORK/tokens.json HS_ADMIN_USER_FILE=$WORK/admin-user
mkdir -p "$WORK/state"; echo adminuser > "$WORK/admin-user"

answer() {   # answer <side> <command...>
  local side=$1 rc=0; shift
  timeout 30 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
both() {   # both <what> <words...>: token.sh --list and the program, the same words after `list`
  local what=$1; shift
  answer sh bash "$SCRIPTS/token.sh" --list "$@"
  answer rs "$bin" token-store sys-list "$@"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 600) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 600) $(head -c 300 "$WORK/rs.err")"; fi
}

echo "-- no token yet"
both "an empty store" 
both "an empty store, one owner" --owner anna
echo "-- some tokens"
for row in "t1 adminuser local admin 30" "t2 anna domain viewer 5" "t3 anna domain app-manager 90" "t4 bob domain viewer 1"; do
  read -r name owner realm role days <<<"$row"
  "$bin" token-store create --name "$name" --owner "$owner" --realm "$realm" --role "$role" --days "$days" >/dev/null 2>&1 || fail "could not make $name"
done
both "every token"
both "the tokens of one owner" --owner anna
both "the tokens of an owner with none" --owner nobody
both "--owner without a value" --owner
both "--owner with an empty value" --owner ""
both "a word that is no option" junk
both "an option after other words" junk --owner anna
both "an owner and a word after it" --owner anna extra
both "--owner twice" --owner anna --owner bob
both "the owner is case sensitive" --owner Anna

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys token list --owner anna
check_eq "the row runs hobnix token-store sys-list" "token-store sys-list --owner anna" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
finish

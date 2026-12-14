#!/usr/bin/env bash
# `hobnix help [--all]` (rust/hobnix-cli/src/help.rs, #1428 steps 3 and 5) prints the same text as `HS_PLAIN=1 hs help [--all]`, for the core rows, with
# the capabilities off, with some on, and with one switched off again. The
# shell dispatcher is the reference, with no package enabled. The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; skipped (77) without one.
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_LOG HS_CALLER HS_REGISTRY
export HS_PLAIN=1 HS_LANG=en
mkdir -p "$WORK/packages" "$WORK/state"
export HS_PACKAGES_DIR=$WORK/packages HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_CAPABILITIES_FILE=$WORK/capabilities
same() {   # same <label> <words...>
  local label=$1; shift
  bash "$root/scripts/lib/hs.sh" help "$@" > "$WORK/shell.txt" 2>/dev/null
  HS_SCRIPTS=$root/scripts "$bin" help "$@" > "$WORK/rust.txt" 2> "$WORK/rust.err"
  check_eq "$label: exit 0 and nothing on stderr" "0:" "$?:$(cat "$WORK/rust.err")"
  if cmp -s "$WORK/shell.txt" "$WORK/rust.txt"; then pass "$label: the same bytes as hs help $*"; else fail "$label differs from hs help $*: $(diff "$WORK/shell.txt" "$WORK/rust.txt" | head -n 6 | tr '\n' ' ')"; fi
}
: > "$HS_CAPABILITIES_FILE"
same "no capability on" --all
same "no capability on"
printf '%s\n' backup ad dashboard vps > "$HS_CAPABILITIES_FILE"
same "capabilities on" --all
same "capabilities on"
printf 'backup\n' > "$HS_STATE_DIR/capabilities-off"
same "backup switched off again"
check_eq "a bad word is refused (exit 1)" 1 "$(HS_SCRIPTS=$root/scripts "$bin" help extra >/dev/null 2>&1; echo $?)"
finish

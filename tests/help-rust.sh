#!/usr/bin/env bash
# `hobnix help --all` (rust/hobnix-cli/src/help.rs, #1428 step 3) prints the same text as `HS_PLAIN=1 hs help --all`, for the core rows. The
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
mkdir -p "$WORK/packages"
HS_PACKAGES_DIR=$WORK/packages bash "$root/scripts/lib/hs.sh" help --all > "$WORK/shell.txt" 2>/dev/null
HS_SCRIPTS=$root/scripts "$bin" help --all > "$WORK/rust.txt" 2> "$WORK/rust.err"
check_eq "hobnix help --all exits 0" 0 "$?"
check_eq "it writes nothing to stderr" "" "$(cat "$WORK/rust.err")"
if cmp -s "$WORK/shell.txt" "$WORK/rust.txt"; then pass "the same bytes as hs help --all"; else fail "differs from hs help --all: $(diff "$WORK/shell.txt" "$WORK/rust.txt" | head -n 6 | tr '\n' ' ')"; fi
check_eq "help without --all is refused (exit 1)" 1 "$(HS_SCRIPTS=$root/scripts "$bin" help >/dev/null 2>&1; echo $?)"
finish

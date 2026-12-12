#!/usr/bin/env bash
# `hobnix registry` (rust/hobnix-cli/src/registry.rs, #1428 step 2) prints the same text as `hs sys registry` for the core rows. The
# shell dispatcher is the reference, with no package enabled (HS_PACKAGES_DIR empty). The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix;
# without one the test is skipped (77).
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
mkdir -p "$WORK/packages"
HS_PACKAGES_DIR=$WORK/packages bash "$root/scripts/lib/hs.sh" sys registry > "$WORK/shell.txt" 2>/dev/null
HS_SCRIPTS=$root/scripts "$bin" registry > "$WORK/rust.txt" 2> "$WORK/rust.err"
check_eq "hobnix registry exits 0" 0 "$?"
check_eq "hobnix registry writes nothing to stderr" "" "$(cat "$WORK/rust.err")"
if cmp -s "$WORK/shell.txt" "$WORK/rust.txt"; then pass "the same bytes as hs sys registry"; else fail "differs from hs sys registry: $(diff "$WORK/shell.txt" "$WORK/rust.txt" | head -n 4 | tr '\n' ' ')"; fi
check_eq "an argument is refused (exit 1)" 1 "$(HS_SCRIPTS=$root/scripts "$bin" registry extra >/dev/null 2>&1; echo $?)"
finish

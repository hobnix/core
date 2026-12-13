#!/usr/bin/env bash
# `hobnix complete` (rust/hobnix-cli/src/complete.rs, #1428 step 4) gives the same candidates as `hs sys complete`, for the core rows. The
# shell dispatcher is the reference, run with LC_ALL=C (the Rust order is byte order) and a seeded, fresh cache of value lists, so no
# program (zpool, incus, wbinfo) runs. Binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; skipped (77) without one.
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
export LC_ALL=C HS_LANG=en HS_COMPLETE_DIR=$WORK/complete HS_PACKAGES_DIR=$WORK/packages
mkdir -p "$HS_COMPLETE_DIR" "$HS_PACKAGES_DIR"
printf 'media\nphotos\n' > "$HS_COMPLETE_DIR/shares"; printf 'bulk\nfast\n' > "$HS_COMPLETE_DIR/pools"
printf 'web\n' > "$HS_COMPLETE_DIR/cts"; printf 'ann\nbob\n' > "$HS_COMPLETE_DIR/users"
printf 'family\n' > "$HS_COMPLETE_DIR/groups"; printf 'ata-disk1\n' > "$HS_COMPLETE_DIR/disks"
same() {   # same <typed words...>
  local label="complete: ${*:-(nothing)}"
  bash "$root/scripts/lib/hs.sh" sys complete "$@" > "$WORK/shell.txt" 2>/dev/null
  HS_SCRIPTS=$root/scripts "$bin" complete "$@" > "$WORK/rust.txt" 2>/dev/null
  if cmp -s "$WORK/shell.txt" "$WORK/rust.txt"; then pass "$label"; else fail "$label differs: $(diff "$WORK/shell.txt" "$WORK/rust.txt" | head -n 4 | tr '\n' ' ')"; fi
}
same
same share
same ct
same sys
same sys ct
same disk
same backup
same pool
same share media
same nonexistent word
finish

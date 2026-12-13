#!/usr/bin/env bash
# `hobnix complete` (rust/hobnix-cli/src/complete.rs, #1428 steps 4 and 9) gives the same candidates as `hs sys complete`. The shell dispatcher
# is the reference, run with LC_ALL=C (the Rust order is byte order). First with a seeded, fresh cache of value lists; then with no cache and
# fake zpool, incus, wbinfo, pdbedit and getent on the PATH, the same files in both caches. Binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; skipped (77) without one.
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
# no cache: the lists come from the programs, and the files that are kept are the same
mkdir -p "$WORK/fakebin" "$WORK/bulk/shares/media" "$WORK/bulk/shares/.hid" "$WORK/bulk/sensitive/docs" "$WORK/bulk/sensitive/media"
fake() { printf '#!/bin/sh\n%s\n' "$2" > "$WORK/fakebin/$1"; chmod +x "$WORK/fakebin/$1"; }
fake zpool 'printf "tank\nrpool\n"'
fake incus 'printf "web\ndb\n"'
fake wbinfo 'if [ "$1" = -u ]; then printf "HOME\\\\carl\nHOME\\\\dora\n"; else printf "HOME\\\\staff\nHOME\\\\admins\n"; fi'
fake pdbedit 'printf "ann:1000:Ann Example\nbob:1001:Bob\n"'
fake getent 'printf "root:x:0:\nfamily:x:2000:ann\nkids:x:2001:\nnobody:x:65534:\n"'
export HS_BULK=$WORK/bulk
fresh() {   # fresh <label> <typed words...>: both start with no cache and keep the same files
  local label="values: $*" rs=$WORK/cache-rust sh=$WORK/cache-shell
  rm -rf "$rs" "$sh"
  PATH=$WORK/fakebin:$PATH HS_COMPLETE_DIR=$sh bash "$root/scripts/lib/hs.sh" sys complete "$@" > "$WORK/shell.txt" 2>/dev/null
  PATH=$WORK/fakebin:$PATH HS_COMPLETE_DIR=$rs HS_SCRIPTS=$root/scripts "$bin" complete "$@" > "$WORK/rust.txt" 2>/dev/null
  if cmp -s "$WORK/shell.txt" "$WORK/rust.txt"; then pass "$label"; else fail "$label differs: $(diff "$WORK/shell.txt" "$WORK/rust.txt" | head -n 4 | tr '\n' ' ')"; fi
  mkdir -p "$sh" "$rs"   # a list that is not cached (the packages) leaves no folder
  if diff -r "$sh" "$rs" > "$WORK/cache.diff" 2>&1; then pass "$label: the same cache files"; else fail "$label: the cache files differ: $(head -n 3 "$WORK/cache.diff" | tr '\n' ' ')"; fi
}
export HS_CAPABILITIES_FILE=$WORK/capabilities HS_STATE_DIR=$WORK/state
mkdir -p "$HS_STATE_DIR"; : > "$HS_CAPABILITIES_FILE"
for typed in "share" "ct" "disk" "pool" "user" "group" "ext"; do fresh "$typed"; done
printf 'ad\n' > "$HS_CAPABILITIES_FILE"
for typed in "user" "group"; do fresh "$typed"; done
domain=$(HS_COMPLETE_DIR=$WORK/cache-rust PATH=$WORK/fakebin:$PATH HS_SCRIPTS=$root/scripts "$bin" complete user)
check_eq "the domain users come from wbinfo when ad is on, not from pdbedit" "2 0" "$(printf '%s\n' "$domain" | grep -cx 'carl\|dora') $(printf '%s\n' "$domain" | grep -cx 'ann\|bob')"
finish

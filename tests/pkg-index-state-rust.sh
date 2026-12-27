#!/usr/bin/env bash
# hs sys pkg index: the Rust operation (hobnix_core::ops "pkg index", `hobnix pkg --state`) and `pkg-refresh.sh --state` side by side on the same state
# file. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared: the text on stderr; a file that cannot be read or is no text (both end with exit code 1 or print it: the script writes text only).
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
unset HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_STATE_DIR=$WORK/state
mkdir -p "$HS_STATE_DIR"
file=$HS_STATE_DIR/pkg-index-state
answer() {   # answer <tool>: stdout, then the exit code
  if [ "$1" = bash ]; then bash "$root/scripts/pkg-refresh.sh" --state 2>/dev/null </dev/null; else "$bin" pkg --state 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust)"; }

same "nothing fetched yet: no line"
printf 'repo\tofficial\nlast_ok\t1\nlast_try\t2\nerror\t-\nexpires\t-\nnotified\t-\n' > "$file"; same "the state as written"
printf 'error\tHäuser: no route' > "$file"; same "no newline at the end, letters beyond ASCII"
: > "$file"; same "an empty file"
rm "$file"; mkdir "$file"; same "a folder in its place: no line"
finish

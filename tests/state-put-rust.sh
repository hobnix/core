#!/usr/bin/env bash
# `hobnix state-put` (hobnix_core::system::state_put) and scripts/lib/state_put.py side by side: the same calls on two trees made the same way. The
# exit code and the tree afterwards (names, kinds, modes, owners, content, link targets) must be the same. Not compared, because the program is
# stricter than the script on purpose: the text on the error output; a source that cannot be read (the script moves the old file aside first,
# the program leaves it); a stamp with a / (the program refuses it). Also here: state_put_run (scripts/lib/state-put.sh) picks the right one.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77). No root.
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG
PY=$SCRIPTS/lib/state_put.py
umask 022

fixture() {   # fixture <dir>: a top folder with everything a service could plant, and the sources outside it
  local d=$1
  mkdir -p "$d/top/sub" "$d/top/isdir"
  echo new > "$d/src"; chmod 640 "$d/src"
  head -c 3000007 /dev/zero > "$d/bigsrc"
  echo victim > "$d/victim"
  echo old > "$d/top/old"; echo new > "$d/top/equal"; echo plain > "$d/top/plain"
  mkfifo "$d/top/fifo"
  truncate -s 1T "$d/top/huge"
  ln -s ../victim "$d/top/link"; ln -s .. "$d/top/sub/up"
}
# the tree of a side: kind, mode, owner, path, link target, and the content of small regular files
tree() {
  (cd "$1" && find . -mindepth 1 -printf '%y %m %u %P %l\n' | sort
   find . -type f -size -8M -print0 | sort -z | xargs -0 sha256sum)
}
twin() {   # twin <name> <same|put> <src> <top> <rel> [stamp]: src and top are names in the fixture
  local name=$1 verb=$2 src=$3 top=$4 rel=$5 rc_py=0 rc_rs=0
  shift 5
  (cd "$WORK/py" && timeout 60 python3 -I "$PY" "$verb" "$src" "$PWD/$top" "$rel" "$@" 2>/dev/null) || rc_py=$?
  (cd "$WORK/rs" && timeout 60 "$bin" state-put "$verb" "$src" "$PWD/$top" "$rel" "$@" 2>/dev/null) || rc_rs=$?
  check_eq "$name: the same exit code ($rc_py)" "$rc_py" "$rc_rs"
  check_eq "$name: the same tree" "$(tree "$WORK/py")" "$(tree "$WORK/rs")"
}
fixture "$WORK/py"; fixture "$WORK/rs"

twin "same: equal content"             same src top equal
twin "same: other content"             same src top old
twin "same: a FIFO is not read"        same src top fifo
twin "same: a huge file is not read"   same src top huge
twin "same: a link is not followed"    same src top link
twin "same: a missing file"            same src top nothing
twin "same: a missing folder"          same src top no/file
twin "same: a bad path"                same src top ../victim
twin "put: over an old file"           put src top old s1
twin "put: over a FIFO"                put src top fifo s2
twin "put: over a huge file"           put src top huge s3
twin "put: a link at the file"         put src top link s4
twin "put: a link in the way"          put src top sub/up/x s5
twin "put: a file in the way"          put src top plain/x s6
twin "put: a folder at the file"       put src top isdir s7
twin "put: new folders"                put src top a/b/c s8
twin "put: more than one chunk"        put bigsrc top big s9
twin "put: a fresh state folder"       put src fresh/svc f s10
twin "put: a bad path"                 put src top a/../b s11

echo "-- state_put_run takes the program when it knows the command, else the old script"
. "$SCRIPTS/lib/state-put.sh"
mkdir -p "$WORK/run/top"; echo new > "$WORK/run/src"
printf '#!/bin/sh\necho "$@" >> %s\n[ "$2" != probe ]\n' "$WORK/run/old-calls" > "$WORK/run/old-hobnix"
printf '#!/bin/sh\necho "$@" >> %s\nexec %s "$@"\n' "$WORK/run/new-calls" "$bin" > "$WORK/run/new-hobnix"
chmod +x "$WORK/run/old-hobnix" "$WORK/run/new-hobnix"
HOBNIX_BIN=$WORK/run/new-hobnix state_put_run put "$WORK/run/src" "$WORK/run/top" f s
check_eq "a program that knows state-put does the work" "new 1" "$(cat "$WORK/run/top/f") $(grep -c '^state-put put' "$WORK/run/new-calls")"
HOBNIX_BIN=$WORK/run/old-hobnix state_put_run put "$WORK/run/src" "$WORK/run/top" g s
check_eq "an older program is only asked, the script does the work" "new state-put probe" "$(cat "$WORK/run/top/g") $(cat "$WORK/run/old-calls")"
rc=0; HOBNIX_BIN=$WORK/run/new-hobnix state_put_run put "$WORK/run/src" "$WORK/run/top" ../x s 2>/dev/null || rc=$?
check_eq "a refusal of the program is the answer (exit 2)" 2 "$rc"

finish

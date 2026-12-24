#!/usr/bin/env bash
# hs sys recipes steps <recipe>: the Rust operation (rust:recipes, hobnix_core::ops "recipes steps") and recipe-steps.sh side by side, on the
# same recipe headers. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the row does not promise it:
#   - the text on stderr of a refusal (the program puts "hobnix: " before its sentence);
#   - a header with a line that is not UTF-8 (the program reads it with replacement characters);
#   - words after the container (the row passes the recipe only).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_REGISTRY
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_RECIPES_DIR=$WORK/recipes
mkdir -p "$HS_RECIPES_DIR"

recipe() {   # recipe <name> <run.sh text, printf %b>
  mkdir -p "$HS_RECIPES_DIR/$1"; printf '%b' "$2" > "$HS_RECIPES_DIR/$1/run.sh"
}
same() {   # same <what> <args of the row...>
  local what=$1 a b; shift
  a=$(bash "$root/scripts/recipe-steps.sh" "$@" 2>/dev/null </dev/null; echo "rc=$?")
  b=$("$bin" recipes steps "$@" 2>/dev/null </dev/null; echo "rc=$?")
  check_eq "$what" "$a" "$b"
  [ "$a" = "$b" ] || { printf '%s\n--\n%s\n' "$a" "$b" | head -20; }
}

recipe plain 'echo hi\n'
recipe pages '# step: one|First page\n# help: one|Some | text\n# step: empty|\n# step: lonely\n# ask: A|a|text|||| one\n# ask: B|b|text||||one\n# ask: C|c|text|||||\n# ask: D|d|text|x|y|z|one\n# ask: E|e|text|||z|empty\n# ask: F|f|text|||z|nowhere\n'
recipe dup '# step: one|first\n# step: one|second\n# help: one|a\n# help: one|b\n# help: two|orphan\n'
recipe ids '# step: Bad Id|x\n# step: -no|x\n# step: 0ok|zero\n# step: a_b|x\n# step: '"$(printf 'x%.0s' $(seq 41))"'|long\n# step: '"$(printf 'x%.0s' $(seq 42))"'|toolong\n'
recipe crlf '# step: one|Label\r\n# help: one|Help\r\n# ask: A|a|text||||one\r\n# step: two|Tab\there\n# help: two|Tab\there\r\n'
recipe spaced '#step: no|x\n# step:  one|x\n# step: two|  lead\n  # step: three|x\n'
recipe asks8 '# step: s|S\n# ask: A|a|t|d|p|w|s|extra\n# ask: B|b|t|d|p|w|s|\n# ask: C|c|t|d|p|w\n'

echo "-- rows"
for r in plain pages dup ids crlf spaced asks8; do same "recipe $r" "$r"; done
echo "-- refusals"
same "no such recipe" nothing
same "bad name" Bad
same "no name"
same "bad container" pages Bad
same "a container" pages web
same "an empty container" pages ""
check_eq "a third word is refused" 1 "$("$bin" recipes steps pages web x >/dev/null 2>&1; echo $?)"
finish

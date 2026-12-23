#!/usr/bin/env bash
# hs sys preset list: the Rust operation (rust:preset, hobnix_core::ops "preset list") and scripts/preset.sh --list (scripts/preset.py sysrows)
# side by side, over the same presets folder (HS_PRESETS_DIR). The contract of the row is stdout and the exit code: both must be the same,
# byte for byte. Not compared, because the script does not do what it says or the row does not promise it:
#   - the text of an error (the script ends in a Python traceback or a message, the program in its own); only "fails, exit 1" is compared,
#     and what the script printed before it failed (the rows of the files before the broken one) is not;
#   - values that are not texts (a title of 5, a capability of 1): the script prints them with str(), the program refuses them;
#   - text that is not UTF-8 in a preset.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, python3 or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3 (the script uses it)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
DIR=$WORK/presets

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <lines> [folder]
  local folder=${3:-$DIR}
  answer sh env HS_PRESETS_DIR="$folder" bash "$SCRIPTS/preset.sh" --list
  answer rs env HS_PRESETS_DIR="$folder" "$bin" preset --list
  same_answer "$1"
  check_eq "$1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
fails() {   # fails <what> <folder>: both end with exit 1
  answer sh env HS_PRESETS_DIR="$2" bash "$SCRIPTS/preset.sh" --list
  answer rs env HS_PRESETS_DIR="$2" "$bin" preset --list
  check_eq "$1: exit codes" "1 1" "$(cat "$WORK/sh.rc") $(cat "$WORK/rs.rc")"
}

echo "-- shell and Rust give the same lines"
mkdir -p "$DIR"
compare "an empty folder" 0
n=$(find "$root/presets" -name '*.toml' | wc -l | tr -d ' ')
compare "the presets of the checkout" "$n" "$root/presets"
printf 'title = "Plain"\n' > "$DIR/b.toml"
printf '[machine]\ncapabilities = ["samba", "backup"]\n' > "$DIR/a.toml"
printf 'title = ""\ndescription = "  one\\n  two\\t three  "\n[machine]\ncapabilities = []\n' > "$DIR/c-empty.toml"
printf 'title = "Titled"\ntitle_de = "Betitelt"\ndescription = "Long"\ndescription_de = "Lang"\n[machine]\ncapabilities = ["x", " y  z "]\nother = 1\n[settings]\nk = "v"\n' > "$DIR/d.toml"
printf 'description = "\\u00a0nbsp\\u00a0 and \\u2003em\\u2003"\ntitle = "\\u00e4\\u00f6 Umlaut"\n' > "$DIR/e-unicode.toml"
printf '[machine]\ncapabilities = "not a list"\n' > "$DIR/f-notlist.toml"
printf 'title = "Not a preset"\n' > "$DIR/readme.txt"
mkdir "$DIR/h.toml.d"
compare "titles, descriptions, white space, capabilities, other files" 6
printf '[machine]\ncapabilities = ["a"]\n' > "$DIR/B.toml"
printf 'title = "Upper"\n' > "$DIR/Z-upper.toml"
printf 'title = "dash-1"\n' > "$DIR/a-1.toml"
printf 'title = "under"\n' > "$DIR/a_1.toml"
compare "the order of names (bytes, with the suffix)" 10

echo "-- a broken folder or file"
printf 'this is not toml' > "$DIR/zz.toml"
fails "a file that is not TOML" "$DIR"
rm "$DIR/zz.toml"
printf 'machine = 5\n' > "$DIR/zz.toml"
fails "machine that is no table" "$DIR"
rm "$DIR/zz.toml"
mkdir "$DIR/zz.toml"
fails "a folder with the name of a preset" "$DIR"
rmdir "$DIR/zz.toml"
compare "a folder that is not there: the script goes on to the checkout" "$n" "$WORK/nowhere"

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys preset list
check_eq "the row runs hobnix preset --list" "preset --list" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh env HS_PRESETS_DIR="$DIR" bash "$SCRIPTS/preset.sh" --list
  answer rs env HS_PRESETS_DIR="$DIR" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys preset list
  same_answer "hs sys preset list without the program runs preset.sh"
fi
finish

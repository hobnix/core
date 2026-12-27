#!/usr/bin/env bash
# hs sys rebuild pending: the Rust operation (rust:rebuild, hobnix_core::ops "rebuild pending") and scripts/pending-rebuild.sh side by side, on the
# same machine.toml and the same copy that hs rebuild keeps. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the row does not promise it:
#   - the text on stderr of a refusal (the program puts "hobnix: " before its sentence);
#   - a float: Python writes `1e+16`, the program `10000000000000000`; no option of machine.toml.example is a float;
#   - the words after --list: both ignore them.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3 (the script's reader)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1
export HS_STATE_DIR=$WORK/state HS_MACHINE_FILE=$WORK/machine.toml
mkdir -p "$HS_STATE_DIR"
built=$HS_STATE_DIR/machine.toml.built

answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then bash "$root/scripts/pending-rebuild.sh" "$@" 2>/dev/null </dev/null; else "$bin" rebuild "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() {   # same <label>: now and built are in place
  check_eq "$1" "$(answer bash --list)" "$(answer rust --list)"
}
case_of() {   # case_of <label> <built text> <now text>
  printf '%s' "$2" > "$built"; printf '%s' "$3" > "$HS_MACHINE_FILE"; same "$1"
}

echo "-- the list"
rm -f "$built" "$HS_MACHINE_FILE"
same "neither file: nothing"
printf 'hostName = "hs"\n' > "$HS_MACHINE_FILE"
same "no copy kept yet: nothing"
rm -f "$HS_MACHINE_FILE"; printf 'hostName = "hs"\n' > "$built"
same "no machine.toml: nothing"
base=$'hostName = "hs"\nsyncEveryHours = 12\ngpu = "nvidia"\n'
case_of "same file: nothing waits" "$base" "$base"
case_of "a changed, a new and a removed option" "$base" $'hostName = "hs"\nsyncEveryHours = 6\nsmbAllow = ["10.0.0.0/24"]\n'
case_of "a file that does not parse: nothing" "$base" $'not toml [[[\n'
case_of "a copy that does not parse: nothing" $'not toml [[[\n' "$base"
case_of "empty files" "" ""
case_of "an empty copy: every option is new" "" "$base"
case_of "an empty file: every option is removed" "$base" ""
printf '\xff\xfe' > "$built"; printf '%s' "$base" > "$HS_MACHINE_FILE"
same "a copy that is not UTF-8: nothing"

echo "-- the values"
case_of "bool, number and text" $'a = true\nb = 1\nc = "x"\n' $'a = false\nb = 2\nc = "y"\n'
case_of "an array" $'l = ["a", "b"]\n' $'l = ["a", "c", "d"]\n'
case_of "a nested table keeps the order of the file" $'hostName = "hs"\n' $'hostName = "hs"\nadDomain = { realm = "B.LAN", workgroup = "B", alpha = 1 }\n'
case_of "a nested table changed in one key" $'vlans = { iot = 20, guest = 30 }\n' $'vlans = { iot = 20, guest = 31 }\n'
case_of "the order of the keys of a table alone is no change" $'vlans = { a = 1, b = 2 }\n' $'vlans = { b = 2, a = 1 }\n'
case_of "an array of tables" $'x = [{ k = 1 }, { k = 2 }]\n' $'x = [{ k = 1 }, { k = 3 }]\n'
case_of "escapes: quote, backslash, tab, newline" $'a = "x"\n' $'a = "q\\"uote \\\\ tab\\there nl\\nthere"\n'
case_of "other control characters" $'a = "x"\n' $'a = "bell\\u0007 bs\\b ff\\f cr\\r del\\u007f"\n'
case_of "a text with letters beyond ASCII" $'a = "x"\n' $'a = "Grüße ä ö 日本語"\n'
case_of "keys that sort apart: upper case, digits, dashes" $'B = 1\na = 1\n_9 = 1\n' $'B = 2\na = 2\n_9 = 2\n'
case_of "a text of 60 characters stays" $'a = "x"\n' "a = \"$(printf 'y%.0s' $(seq 1 56))\""$'\n'
case_of "a value of 61 characters is cut" $'a = "x"\n' "a = \"$(printf 'y%.0s' $(seq 1 57))\""$'\n'
case_of "a long value is cut at 60 characters" $'a = "x"\n' "a = \"$(printf 'y%.0s' $(seq 1 90))\""$'\n'
case_of "a long value with letters beyond ASCII is cut by characters" $'a = "x"\n' "a = \"$(printf 'ä%.0s' $(seq 1 90))\""$'\n'
case_of "a cut in the middle of an escape" $'a = "x"\n' "a = \"$(printf 'y%.0s' $(seq 1 55))\\\\\\\\\\\\\\\\yy\""$'\n'

case_of "a date and a time" $'a = "x"\n' $'a = 2026-12-27\nb = 07:32:00\nc = 2026-12-27 07:32:00\n'
case_of "offsets and fractions of a time" "" $'a = 2026-12-27T07:32:00Z\nb = 2026-12-27T07:32:00.5+01:00\nc = 07:32:00.000\nd = 2026-12-27T07:32:00.1234567-00:00\n'
case_of "a date inside an array and a table" "" $'a = [2026-12-27, 2027-01-01]\nt = { at = 07:32:00 }\n'

echo "-- the words of the call"
printf '%s' "$base" > "$built"; printf '%s' $'hostName = "hs"\n' > "$HS_MACHINE_FILE"
check_eq "extra words after --list are ignored" "$(answer bash --list extra words)" "$(answer rust --list extra words)"
check_eq "no word is a usage error" "$(answer bash)" "$(answer rust)"
check_eq "another word is a usage error" "$(answer bash pending)" "$(answer rust pending)"
finish

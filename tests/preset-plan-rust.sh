#!/usr/bin/env bash
# hs sys preset plan: the Rust operation (rust:preset, hobnix_core::ops "preset plan") and scripts/preset-change.sh plan side by side, over the same
# presets folder (HS_PRESETS_DIR), machine.toml (HS_MACHINE_FILE) and settings folder (HS_SETTINGS_DIR, HS_ETC_DIR for the old files). The contract
# of the row is stdout and the exit code: both must be the same, byte for byte. Not compared, because the script does not do what it says or the
# row does not promise it:
#   - a preset with a key that is not an option, or in the table of the other store, or a value that is no text (a date, a float with an exponent,
#     a setting that is a list): the script prints the rows before it and goes on, the program refuses the whole preset (preset.unreadable); the
#     test checks that refusal, its code and that no step line comes with it;
#   - a title that is no text, a recipes value that is no list of texts (the script prints them with str() or ends in a traceback).
# The program reads config/items.gen.json, the script config/schema.toml: the test also checks that both give the same options and stores.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, python3 or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3 (the script reads machine.toml and the presets with it)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_SCHEMA HS_ITEMS_FILE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C PYTHONUTF8=1
export HS_SCRIPTS=$SCRIPTS HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_MACHINE_FILE=$WORK/machine.toml
export HS_SETTINGS_DIR=$WORK/settings HS_PRESETS_DIR=$WORK/presets
mkdir -p "$HS_STATE_DIR" "$HS_ETC_DIR" "$HS_SETTINGS_DIR" "$HS_PRESETS_DIR"

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <lines of the answer> <exit code> <preset name> [action]
  local action=${5:-apply}
  answer sh bash "$SCRIPTS/preset-change.sh" plan "$action" "$4"
  answer rs "$bin" preset plan "$action" "$4"
  same_answer "$1"
  check_eq "$1: lines and exit code" "$2 $3" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
preset() { printf '%s\n' "$2" > "$HS_PRESETS_DIR/$1.toml"; }
reset() { rm -f "$HS_MACHINE_FILE" "$HS_SETTINGS_DIR"/* "$HS_ETC_DIR"/*; : > "$HS_MACHINE_FILE"; }

echo "-- the options and stores: items.gen.json is what schema.toml says"
same=$(python3 - "$root" <<'PY'
import json, sys
sys.path.insert(0, sys.argv[1] + "/scripts/lib")
import schema_options
items = json.load(open(sys.argv[1] + "/config/items.gen.json"))["items"]
print("same" if schema_options.options() == {i["key"]: i["store"] for i in items} else "different")
PY
)
check_eq "schema.toml and items.gen.json have the same options and stores" "same" "$same"

echo "-- the shipped presets"
rm -rf "$HS_PRESETS_DIR"; cp -r "$root/presets" "$HS_PRESETS_DIR"
reset
for name in minimal edge example-server; do
  answer sh bash "$SCRIPTS/preset-change.sh" plan apply "$name"
  answer rs "$bin" preset plan apply "$name"
  same_answer "the shipped preset $name, nothing set"
  check_eq "$name: status ok" "status ok 0" "$(head -1 "$WORK/sh.out" | tr '\t' ' ') $(cat "$WORK/sh.rc")"
done
printf 'role = "edge"\ngpu = "none"\n' > "$HS_MACHINE_FILE"; printf 'zoraxy\n' > "$HS_SETTINGS_DIR/reverseProxy"
for name in edge example-server; do
  answer sh bash "$SCRIPTS/preset-change.sh" plan apply "$name"
  answer rs "$bin" preset plan apply "$name"
  same_answer "the shipped preset $name, some set"
done

echo "-- what is set"
rm -rf "$HS_PRESETS_DIR"; mkdir -p "$HS_PRESETS_DIR"
preset mix 'title = "Mix"
[machine]
role = "edge"
gpu = "nvidia"
capabilities = ["a", "b"]
[settings]
dashboard = "web"
backupNewShares = "false"
reverseProxy = "zoraxy"'
reset
compare "nothing is set" 10 0 mix
printf 'role = "x"\n# gpu = "amd"\n' > "$HS_MACHINE_FILE"
compare "a key is set, a commented one is not" 10 0 mix
printf 'role = "x"\ngpu = 1\ncapabilities = []\n' > "$HS_MACHINE_FILE"
printf 'a\n' > "$HS_SETTINGS_DIR/dashboard"; : > "$HS_SETTINGS_DIR/reverseProxy"
compare "an empty setting file is not set" 9 0 mix
printf 'web\n' > "$HS_SETTINGS_DIR/dashboard"; printf 'x\n' > "$HS_SETTINGS_DIR/reverseProxy"; printf 'false\n' > "$HS_SETTINGS_DIR/backupNewShares"
compare "everything set" 10 0 mix
reset; printf 'on\n' > "$HS_ETC_DIR/backup-new-shares"
compare "a setting only in the old file of /etc/hs" 10 0 mix
rm -f "$HS_MACHINE_FILE"
compare "no machine.toml" 10 0 mix
printf 'this is not toml [[[\n' > "$HS_MACHINE_FILE"
compare "machine.toml that does not parse" 10 0 mix
reset
printf 'role = "x"\n' > "$HS_MACHINE_FILE"
preset only-settings 'title = "S"
[settings]
dashboard = "web"'
compare "settings only: no rebuild note" 4 0 only-settings
preset empty ''
compare "a preset that sets nothing" 4 0 empty

echo "-- the title"
reset
preset t1 'title_en = "English"
title = "Plain"'
compare "title_en first" 4 0 t1
preset t2 'title_en = ""
title = "Plain"'
compare "an empty title_en: title" 4 0 t2
preset t3 'title = ""'
compare "an empty title" 4 0 t3
preset t4 '[settings]
dashboard = "web"'
compare "no title: the name" 4 0 t4

echo "-- the values, as the script writes them"
reset
preset values '[machine]
role = "a\"b\\c\nd é ü 日本"
gpu = 1
capabilities = [true, 2, "x", []]
adDomain = { realm = "R", workgroup = "W", nested = { a = 1 } }
timeZone = ""
[settings]
dashboard = "with space"
backupNewShares = true'
compare "quotes, backslash, line break, accents, lists and tables" 11 0 values
preset floats '[machine]
role = 1.5
gpu = 100.0
capabilities = 0.0001'
compare "floats" 7 0 floats

echo "-- refused"
reset
preset ok '[settings]
dashboard = "web"'
compare "an unknown action" 3 1 ok frobnicate
compare "no preset of this name" 3 1 nothere
for bad in "Ok" "-ok" "ok_x" "ok.x" "a b"; do compare "the name '$bad'" 3 1 "$bad"; done
compare "a name of 41 letters that is no file" 3 1 "$(printf 'a%.0s' $(seq 41))"
compare "a name of 42 letters" 3 1 "$(printf 'a%.0s' $(seq 42))"
compare "an empty name" 3 1 ""
preset broken 'this is not toml [[['
compare "a preset that does not parse" 3 1 broken
rm -rf "$HS_PRESETS_DIR"
compare "no presets folder" 3 1 ok

echo "-- a preset the script half reads: the program refuses all of it"
mkdir -p "$HS_PRESETS_DIR"
for case in 'unknown option:[machine]
role = "edge"
nonsense = 1' 'option in the wrong table:[machine]
dashboard = "web"' 'machine option in settings:[settings]
role = "edge"' 'a table that is no table:machine = 5' 'a date:[machine]
role = 2026-01-01' 'an exponent:[machine]
gpu = 1e20' 'a setting list:[settings]
dashboard = ["a"]' 'a setting with a line break:[settings]
dashboard = "a\nb"'; do
  what=${case%%:*}; text=${case#*:}
  preset bad "$text"
  answer rs "$bin" preset plan apply bad
  check_eq "$what: exit code 1 and the code" "1 preset.unreadable 0" "$(cat "$WORK/rs.rc") $(awk -F'\t' '$1 == "code" { print $2 }' "$WORK/rs.out") $(grep -c '^step' "$WORK/rs.out")"
  check_eq "$what: status refused first" "status refused" "$(head -1 "$WORK/rs.out" | tr '\t' ' ')"
done

echo "-- the row"
rm -rf "$HS_PRESETS_DIR"; mkdir -p "$HS_PRESETS_DIR"; preset ok '[settings]
dashboard = "web"'
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys preset plan apply ok
check_eq "the row runs hobnix preset plan apply ok" "preset plan apply ok" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/preset-change.sh" plan apply ok
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys preset plan apply ok
  same_answer "hs sys preset plan without the program runs preset-change.sh"
fi
echo "-- start is not the program's"
check_eq "the row of start is the script" "preset-change.sh" "$(awk -F'\t' '$2 == "sys preset start <action>" { print $3 }' "$SCRIPTS/lib/registry.tsv")"
finish

#!/usr/bin/env bash
# hs sys config list: the Rust operation (rust:config, hobnix_core::ops "config list", which reads config/items.gen.json) and `config-read.sh list`
# (config-list.py, which loads config/schema.toml) side by side, on the real schema of this checkout, with the same machine.toml, runtime settings,
# old files of /etc/hs and overlay of installed packages. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the row does not promise it:
#   - the text on stderr of a refusal (the program puts "hobnix: " before its sentence);
#   - a TOML date or time as the value of an option: the script ends with exit code 2 after the lines it printed before, the program with exit code 2
#     and no line (the lines of a read come together);
#   - a machine.toml or setting file that is not UTF-8 (the script ends with a Python error, the program reads it as missing);
#   - `config check`, which stays in the script.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_SETTINGS_DIR HS_SCHEMA HS_ITEMS_FILE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C PYTHONUTF8=1
export HS_SCRIPTS=$SCRIPTS
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_MACHINE_FILE=$WORK/machine.toml HS_GENERATED_DIR=$WORK/generated
mkdir -p "$HS_STATE_DIR/settings" "$HS_ETC_DIR" "$HS_GENERATED_DIR"
settings=$HS_STATE_DIR/settings

answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then bash "$root/scripts/config-read.sh" "$@" 2>/dev/null </dev/null; else "$bin" config "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash list)" "$(answer rust list)"; }
machine() { printf '%b' "$1" > "$HS_MACHINE_FILE"; }

echo "-- the options with nothing set"
rm -f "$HS_MACHINE_FILE"
same "no machine.toml: the defaults of the example"
machine ''; same "an empty machine.toml"
check_eq "the listing is not empty" "yes" "$([ "$(answer rust list | wc -l)" -gt 100 ] && echo yes || echo no)"

echo "-- values of every kind in machine.toml"
machine 'hostName = "nas"\nwebPort = 8080\nmetrics = true\ncapabilities = ["metrics", "samba"]\nadDomain = { realm = "HOME.LAN", workgroup = "HOME" }\nvlans = { iot = 20, guest = 30 }\npools = { zeta = 1, alpha = 2 }\nsshKeys = ["ssh-ed25519 AAAA a@b"]\n'
same "text, number, flag, list, tables in the order of the file, a secret"
machine 'hostName = "a\\tb  c\\nd"\n'; same "white space inside a text is one space"
machine 'hostName = "Grüße ä 日本語 \\"quoted\\" back\\\\slash"\n'; same "letters beyond ASCII, quotes and a backslash"
machine 'hostName = ""\n'; same "an empty text"
machine 'capabilities = []\nadDomain = {}\n'; same "an empty list and table"
machine 'capabilities = ["a\\tb", "c\\"d", "e\\\\f"]\n'; same "escapes inside a list"
machine 'vlans = { "a b" = 1, c-d = 2, e_f = 3, "" = 4 }\n'; same "table keys that need quotes"
machine 'vlans = { a = { b = { c = [1, 2.5, "x", true] } } }\n'; same "nested tables and lists"
machine 'capabilities = [1, 2.0, true, "x", [1, 2], { a = 1 }]\n'; same "a list of other kinds"
machine 'hostName = "a"\r\nwebPort = 1\r\n'; same "a file saved on Windows"
machine 'hostName = "x"\nunknownKey = "y"\n'; same "an option the schema does not know is not listed"
machine "hostName = \"$(printf 'x%.0s' $(seq 1 600))\"\n"; same "a long value"
for f in 1.5 100.0 1e16 1e15 1e-5 0.0001 0.00001 1.0e+300 123456789.123456789 -0.0 0.1 1e22 5e-324 inf -inf nan 1_000.5; do
  machine "syncEveryHours = $f\n"; same "a float: $f"
done
for n in 0 -1 9223372036854775807 -9223372036854775808 1_000_000 0x1f 0o17 0b11; do
  machine "webPort = $n\n"; same "an integer: $n"
done
machine 'hostName = "x"\nhostName = "y"\n'; same "a key twice does not parse"
machine 'hostName = [[[\n'; same "a file that does not parse: exit code 2 and no line"
machine 'hostName = "x"'; same "no line break at the end"
rm -f "$HS_MACHINE_FILE"

echo "-- runtime settings, their old files and the push addresses"
machine 'hostName = "x"\nlanguage = "de"\nnotifyUrl = "https://machine"\n'
same "a setting that machine.toml still has is not the setting"
rm -f "$settings"/*
printf 'de\n' > "$settings/language"
printf 'false\n' > "$settings/loginMessage"
printf '3\n' > "$settings/dockerCpus"
printf 'a  b\tc\n' > "$settings/quietHours"
printf 'true\nsecond line\n' > "$settings/backupNewShares"
: > "$settings/icons"
same "settings files, the first line counts, an empty file"
printf 'https://example.net/x\n' > "$HS_STATE_DIR/notify-url"; printf 'https://hb\n' > "$HS_STATE_DIR/heartbeat-url"
same "the push addresses: only whether they are set"
: > "$HS_STATE_DIR/notify-url"
same "an empty push address is set"
rm -f "$HS_STATE_DIR/notify-url" "$HS_STATE_DIR/heartbeat-url" "$settings"/*
for file in language icons login-message backup-new-shares notify-url heartbeat-url; do printf 'on\n' > "$HS_ETC_DIR/$file"; done
same "the old files of /etc/hs say on: on and off become true and false for two of them"
for file in language icons login-message backup-new-shares notify-url heartbeat-url; do printf 'off\n' > "$HS_ETC_DIR/$file"; done
same "the old files say off"
for file in language icons login-message backup-new-shares notify-url heartbeat-url; do printf 'other\n' > "$HS_ETC_DIR/$file"; done
printf 'fr\n' > "$settings/language"
same "a settings file wins over the old file"
mkdir -p "$settings/icons"
same "a folder where a settings file belongs is passed over"
rmdir "$settings/icons"
export HS_SETTINGS_DIR=$WORK/other-settings; mkdir -p "$HS_SETTINGS_DIR"; printf 'it\n' > "$HS_SETTINGS_DIR/language"
same "HS_SETTINGS_DIR names another folder"
unset HS_SETTINGS_DIR
rm -f "$settings"/* "$HS_ETC_DIR"/*

echo "-- the options of installed capability packages (schema.overlay.json)"
overlay() { printf '%s' "$1" > "$HS_GENERATED_DIR/schema.overlay.json"; }
machine 'hostName = "x"\n'
overlay '{"items": [{"capability": "demo", "key": "demoName", "default": "\"abc\"", "doc": "# What it is.\n#   indented example\n# More words.", "settable": true}]}'
same "an option with a default and a doc"
overlay '{"items": [{"capability": "demo", "key": "demoName", "default": "\"abc\"", "description": "Some  words\tof help", "settable": 1, "secret": 0}]}'
same "a description instead of a doc"
overlay '{"items": [{"capability": "demo", "key": "noDefault"}]}'
same "no default in machine.toml: not listed"
overlay '{"items": [{"capability": "demo", "key": "inSettings", "store": "settings", "legacy": "demo-legacy", "description": "d"}]}'
printf 'on\n' > "$HS_ETC_DIR/demo-legacy"
same "no default in the settings: listed with an empty default, the old file named by the option"
printf 'x\n' > "$settings/inSettings"
same "and its setting"
overlay '{"items": [{"capability": "demo", "key": "secretOne", "default": "x", "secret": true}, {"capability": "other", "key": "second", "default": "y", "settable": "yes"}]}'
same "a secret and a second package"
overlay '{"items": [{"capability": "demo", "key": "hostName", "default": "\"again\""}]}'
same "a key of the core listed again"
overlay '{"items": [{"capability": "demo", "key": "n", "default": 5}, {"capability": "demo", "key": "b", "default": true}, {"capability": "demo", "key": "l", "default": [1, "a"]}]}'
same "defaults that are not texts"
machine 'hostName = "x"\nsecretOne = "v"\nn = 7\n'
overlay '{"items": [{"capability": "demo", "key": "secretOne", "default": "x", "secret": true}, {"capability": "demo", "key": "n", "default": 5}]}'
same "values in machine.toml for the options of a package"
overlay 'not json'; same "an overlay that is not JSON"
overlay '{"items": "x"}'; same "items that are a text: the script ends with a Python error"
overlay '{"items": ""}'; same "items that are an empty text"
overlay '{"items": {}}'; same "items that are an empty object"
overlay '{"items": {"a": 1}}'; same "items that are an object with members"
overlay '{"items": null}'; same "items that are null"
overlay '{"items": 5}'; same "items that are a number"
overlay '{"items": ["x"]}'; same "an entry that is a text"
overlay '{"items": [5]}'; same "an entry that is a number"
overlay '[]'; same "an overlay that is a list"
overlay '"x"'; same "an overlay that is a text"
overlay 'null'; same "an overlay that is null"
overlay '{}'; same "no items"
rm -f "$HS_GENERATED_DIR/schema.overlay.json"; rm -f "$settings"/* "$HS_ETC_DIR"/*
same "no overlay"

echo "-- the words of the call"
machine 'hostName = "x"\n'
check_eq "extra words after list are ignored" "$(answer bash list extra)" "$(answer rust list extra)"
check_eq "no word is a usage error" "$(answer bash)" "$(answer rust)"
check_eq "another word is a usage error" "$(answer bash bogus)" "$(answer rust bogus)"
finish

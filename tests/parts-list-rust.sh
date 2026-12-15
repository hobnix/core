#!/usr/bin/env bash
# hs sys parts list: the Rust operation (rust:parts, hobnix_core::ops "parts list") and `parts.sh --list` side by side, on the same folders of
# parts, the same file of the built capabilities, the same overlays, tables of capabilities and runtime settings. The contract of the row is
# stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the row does not promise it:
#   - the text on stderr of a refusal (the program puts "hobnix: " before its sentence);
#   - the order of the lines in another locale: nothing in the `hs` path pins the locale, so `sort` in the script follows the one of the caller
#     (en_US.UTF-8 on a default NixOS puts `ab` before `a-c`, the program sorts by bytes); both are run with LC_ALL=C here, which makes them
#     comparable and says nothing about the order on a server (a hardware step compares them there);
#   - a capability.toml, package.toml or setting file that is not UTF-8 (the program reads it as missing);
#   - a setting key that is a path (`../x`): the script reads that file, the program says it is not set; no table of capabilities has one.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_PACKAGES_DIR HS_REGISTRY HS_SETTINGS_DIR HS_CAPABILITIES_TSV_OVERLAY
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=$WORK/core.tsv
export HS_PACKAGES_DIR=$WORK/packages
mkdir -p "$HS_STATE_DIR/settings" "$HS_ETC_DIR" "$HS_PACKAGES_DIR" "$HS_STATE_DIR/generated"
: > "$HS_CAPABILITIES_TSV"

answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then bash "$root/scripts/parts.sh" "$@" 2>/dev/null </dev/null; else "$bin" parts "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash --list)" "$(answer rust --list)"; }
part() {   # part <name> [module.nix: yes] [capability.toml text] [package.toml text]
  mkdir -p "$HS_PACKAGES_DIR/$1"
  [ "${2:-}" != yes ] || : > "$HS_PACKAGES_DIR/$1/module.nix"
  [ -z "${3:-}" ] || printf '%b' "$3" > "$HS_PACKAGES_DIR/$1/capability.toml"
  [ -z "${4:-}" ] || printf '%b' "$4" > "$HS_PACKAGES_DIR/$1/package.toml"
  return 0
}
setting() { printf '%b' "$2" > "$HS_STATE_DIR/settings/$1"; }

echo "-- the folders and the manifests"
part metrics yes 'name = "metrics"\ntitle = "Metrics (Prometheus)"\n'
part games no 'name = "games"\ntitle = "Game PCs"\nextension = true\n'
part edge-mail no 'name = "edge-mail"\ntitle = "Edge mail"\n'
part capkg no '' 'kind = "capability"\ntitle = "Cap pkg"\nmodule = "module.nix"\n'
part spaced no '' 'kind\t=  "capability"\ntitle\t=\t"Spaced"  \nmodule="x"\n'
part capnomod no '' 'kind = "capability"\n'
part recipe no '' 'kind = "recipe"\ntitle = "Recipe"\nmodule = "x"\n'
part both yes 'name = "both"\ntitle = "From capability.toml"\n' 'kind = "capability"\ntitle = "From package.toml"\n'
part quoted no 'title = "A \\"quoted\\" word"\n'
part tabbed no 'title = "tab\there"\n'
part empty-title no 'title = ""\n'
part no-quote no 'title = unquoted\n'
part two-titles no 'title = "first"\ntitle = "second"\n'
part comment no '# title = "hidden"\nname = "comment"\n'
part trailing no 'title = "with trailing"   \r\n'
part inner-quote no 'title = "a" b "c"\n'
part ext-false no 'extension = false\n'
part ext-true-ish no 'extension = truely\n'
part ext-spaced no 'extension\t=\ttrue\n'
part mod-comment no 'module_extra = "x"\n'
part mod-key no 'module = "m"\n'
part Upper yes 'title = "Upper"\n'
part 1digit yes 'title = "x"\n'
part under_score yes 'title = "x"\n'
part a-b yes 'title = "dash"\n'
part ab yes 'title = "plain"\n'
part a yes 'title = "short"\n'
part .hidden yes 'title = "hidden"\n'
part "$(printf 'n%.0s' $(seq 1 31))" yes 'title = "longest"\n'
part "$(printf 'n%.0s' $(seq 1 32))" yes 'title = "too long"\n'
mkdir -p "$HS_PACKAGES_DIR/no-manifest"; : > "$HS_PACKAGES_DIR/no-manifest/module.nix"
: > "$HS_PACKAGES_DIR/afile"
ln -s metrics "$HS_PACKAGES_DIR/linked"
ln -s nowhere "$HS_PACKAGES_DIR/broken"
same "every kind of folder and manifest, nothing on"

echo "-- what switches a part on"
printf 'metrics\nab\r\nspaced\n' > "$HS_CAPABILITIES_FILE"
same "the built file: a line has to be the whole name (a carriage return makes another line)"
printf 'games\n' > "$HS_STATE_DIR/capabilities-on"
same "capabilities-on switches one on at once"
printf 'metrics\n' > "$HS_STATE_DIR/capabilities-off"
same "capabilities-off wins over the built file"
printf 'metrics\ngames' > "$HS_STATE_DIR/capabilities-off"
same "a last line without a newline"
rm -f "$HS_STATE_DIR/capabilities-on" "$HS_STATE_DIR/capabilities-off" "$HS_CAPABILITIES_FILE"
same "none of the files is there"
: > "$HS_CAPABILITIES_FILE"; : > "$HS_STATE_DIR/capabilities-on"; : > "$HS_STATE_DIR/capabilities-off"
same "all of them are empty"
rm -f "$HS_STATE_DIR/capabilities-on" "$HS_STATE_DIR/capabilities-off" "$HS_CAPABILITIES_FILE"

echo "-- a runtime setting that implies a part"
t=$'\t'
printf '# GENERATED\nmetrics%sdashboard%sMetrics\ngames%sa,b c%sGames\nedge-mail%sbroken%sEdge\ncapkg%s%sCap\nab%sone,two%sAB\nspaced%sunset%sS\n' \
  "$t" "$t" "$t" "$t" "$t" "$t" "$t" "$t" "$t" "$t" "$t" "$t" > "$HS_CAPABILITIES_TSV"
same "a table, no setting is set"
setting dashboard 'true\n';          same "a setting that is true"
setting dashboard 'false\n';         same "false"
setting dashboard '0\n';             same "0"
setting dashboard '\n';              same "an empty line"
setting dashboard '';                same "an empty file"
setting dashboard '1\n';             same "1"
setting dashboard 'no\n';            same "no (any other text is on)"
setting dashboard 'false\ntrue\n';   same "only the first line counts"
setting dashboard ' false\n';        same "a space before the value is a value"
rm -f "$HS_STATE_DIR/settings/dashboard"
setting a 'false\n'; setting b '0\n'; setting c 'yes\n'
same "the last of several settings of a row decides when the others are off"
setting c 'false\n'; setting a 'true'
same "a setting without a newline"
setting one '\n'; setting two '2\n'
same "two settings of another row"
rm -f "$HS_STATE_DIR"/settings/*
printf 'metrics%sdashboard%sM\nmetrics%sother%sM\n' "$t" "$t" "$t" "$t" > "$HS_CAPABILITIES_TSV"
setting other 'true\n'
same "a part with two rows in the table"
printf 'metrics%sdashboard%sM\n' "$t" "$t" > "$HS_CAPABILITIES_TSV"
printf 'games%sother%sG\n' "$t" "$t" > "$HS_STATE_DIR/generated/capabilities.tsv"
same "the table of the installed packages is read too"
export HS_CAPABILITIES_TSV_OVERLAY=$WORK/overlay.tsv
printf 'games%sother%sG\n' "$t" "$t" > "$WORK/overlay.tsv"
same "another table of the installed packages"
rm -f "$WORK/overlay.tsv"
same "a table that is not there"
export HS_CAPABILITIES_TSV=$WORK/no-such-table.tsv
same "no core table"
export HS_CAPABILITIES_TSV=$WORK/core.tsv
unset HS_CAPABILITIES_TSV_OVERLAY

echo "-- the old files of /etc/hs that Nix still writes"
rm -f "$HS_STATE_DIR/generated/capabilities.tsv" "$HS_STATE_DIR"/settings/*
: > "$HS_CAPABILITIES_TSV"
i=0
for key in language icons loginMessage backupNewShares notifyUrl heartbeatUrl dashboard; do
  i=$((i + 1)); n=$(printf 'p%s' "$i"); part "$n" no "title = \"$n\"\n"
  printf '%s%s%s%sT\n' "$n" "$t" "$key" "$t" >> "$HS_CAPABILITIES_TSV"
done
same "no old file"
for file in language icons login-message backup-new-shares notify-url heartbeat-url dashboard; do printf 'on\n' > "$HS_ETC_DIR/$file"; done
same "every old file says on (a part is switched on by the ones that have a setting of that name)"
for file in language icons login-message backup-new-shares notify-url heartbeat-url dashboard; do printf 'off\n' > "$HS_ETC_DIR/$file"; done
same "every old file says off: only loginMessage and backupNewShares turn it into false"
for file in language icons login-message backup-new-shares notify-url heartbeat-url dashboard; do printf 'something\n' > "$HS_ETC_DIR/$file"; done
same "another text in the old files"
setting language 'false\n'; setting loginMessage 'false\n'
same "a setting file wins over the old file"
printf 'https://example.net/x\n' > "$HS_STATE_DIR/notify-url"; printf 'false\n' > "$HS_STATE_DIR/heartbeat-url"
same "the push addresses keep their files in the state folder"
export HS_SETTINGS_DIR=$WORK/other-settings; mkdir -p "$HS_SETTINGS_DIR"; printf 'true\n' > "$HS_SETTINGS_DIR/language"
same "HS_SETTINGS_DIR names another folder"
unset HS_SETTINGS_DIR

echo "-- the folders of a checkout and the installed packages (HS_REGISTRY)"
unset HS_PACKAGES_DIR
export HS_REGISTRY=$WORK/tree/lib/registry.tsv
mkdir -p "$WORK/tree/lib"; : > "$HS_REGISTRY"
for r in capabilities packages "state-packages"; do mkdir -p "$WORK/$r"; done
mkdir -p "$WORK/capabilities/first" "$WORK/packages/first" "$WORK/capabilities/only-cap" "$WORK/packages/only-pkg" "$HS_STATE_DIR/packages/current/installed"
printf 'title = "in capabilities"\n' > "$WORK/capabilities/first/capability.toml"
printf 'title = "in packages"\n' > "$WORK/packages/first/capability.toml"
printf 'title = "only cap"\n' > "$WORK/capabilities/only-cap/capability.toml"
printf 'title = "only pkg"\n' > "$WORK/packages/only-pkg/capability.toml"
printf 'kind = "capability"\ntitle = "installed"\nmodule = "m"\n' > "$HS_STATE_DIR/packages/current/installed/package.toml"
same "capabilities, then packages, then the installed ones; the first folder of a name counts"
rm -rf "$WORK/capabilities"; same "no capabilities folder"
rm -rf "$HS_STATE_DIR/packages"; same "no installed packages"
rm -rf "$WORK/packages"; same "no packages folder"

echo "-- the words of the call"
export HS_PACKAGES_DIR=$WORK/packages; mkdir -p "$HS_PACKAGES_DIR"; part metrics yes 'title = "M"\n'
check_eq "extra words after --list are ignored" "$(answer bash --list extra)" "$(answer rust --list extra)"
check_eq "no word is a usage error" "$(answer bash)" "$(answer rust)"
check_eq "another word is a usage error" "$(answer bash --bogus)" "$(answer rust --bogus)"
finish

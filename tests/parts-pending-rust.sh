#!/usr/bin/env bash
# hs sys parts pending: the Rust operation (rust:parts, hobnix_core::ops "parts pending") and `parts.sh --pending` side by side, on the same
# folders of parts, the same machine.toml and the same file of the capabilities the system was built with. The contract of the row is stdout
# and the exit code: both must be the same, byte for byte. `parts.sh --list` is not ported yet.
# Not compared, because the row does not promise it:
#   - the text on stderr of a refusal (the program puts "hobnix: " before its sentence);
#   - the order of the lines in another locale: the script sorts with `sort`, which follows the locale (a name with a dash can come in another
#     place); both are run with LC_ALL=C here, and the program sorts by bytes;
#   - a capability.toml or package.toml that is not UTF-8 (the program reads it as missing).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3 (the script's reader of machine.toml)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_PACKAGES_DIR HS_REGISTRY
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_MACHINE_FILE=$WORK/machine.toml HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=/dev/null HS_SETTINGS_DIR=$WORK/state/settings
mkdir -p "$HS_STATE_DIR"

answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then bash "$root/scripts/parts.sh" "$@" 2>/dev/null </dev/null; else "$bin" parts "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash --pending)" "$(answer rust --pending)"; }
part() {   # part <root> <name> [module.nix] [capability.toml text] [package.toml text]
  mkdir -p "$1/$2"
  [ "${3:-}" != yes ] || : > "$1/$2/module.nix"
  [ -z "${4:-}" ] || printf '%b' "$4" > "$1/$2/capability.toml"
  [ -z "${5:-}" ] || printf '%b' "$5" > "$1/$2/package.toml"
  return 0
}
machine() { printf '%b' "$1" > "$HS_MACHINE_FILE"; }
built() { printf '%b' "$1" > "$HS_CAPABILITIES_FILE"; }

echo "-- one folder of parts (HS_PACKAGES_DIR)"
export HS_PACKAGES_DIR=$WORK/packages
part "$HS_PACKAGES_DIR" metrics yes 'name = "metrics"\n'
part "$HS_PACKAGES_DIR" games no 'name = "games"\nextension = true\n'
part "$HS_PACKAGES_DIR" edge-mail yes 'name = "edge-mail"\n'
part "$HS_PACKAGES_DIR" capkg no '' 'kind = "capability"\ntitle = "Cap"\nmodule = "module.nix"\n'
part "$HS_PACKAGES_DIR" spaced no '' 'kind\t=  "capability"\nmodule="x"\n'
part "$HS_PACKAGES_DIR" capnomod no '' 'kind = "capability"\n'
part "$HS_PACKAGES_DIR" recipe no '' 'kind = "recipe"\nmodule = "x"\n'
part "$HS_PACKAGES_DIR" both no 'name = "both"\n' 'kind = "capability"\nmodule = "x"\n'
part "$HS_PACKAGES_DIR" Upper yes
part "$HS_PACKAGES_DIR" 1digit yes
part "$HS_PACKAGES_DIR" under_score yes
part "$HS_PACKAGES_DIR" a-b yes
part "$HS_PACKAGES_DIR" ab yes
part "$HS_PACKAGES_DIR" a yes
part "$HS_PACKAGES_DIR" .hidden yes
part "$HS_PACKAGES_DIR" "$(printf 'n%.0s' $(seq 1 31))" yes
part "$HS_PACKAGES_DIR" "$(printf 'n%.0s' $(seq 1 32))" yes
: > "$HS_PACKAGES_DIR/afile"
ln -s metrics "$HS_PACKAGES_DIR/linked"
ln -s nowhere "$HS_PACKAGES_DIR/broken"
all='["metrics", "games", "edge-mail", "capkg", "spaced", "capnomod", "recipe", "both", "Upper", "1digit", "under_score", "a-b", "ab", "a", ".hidden", "afile", "linked", "broken"'
all="$all, \"$(printf 'n%.0s' $(seq 1 31))\", \"$(printf 'n%.0s' $(seq 1 32))\"]"
machine "capabilities = $all\n"
rm -f "$HS_CAPABILITIES_FILE"
same "everything switched on, nothing built: the parts with a module"
built 'metrics\nab\n'
same "some are built"
built 'metrics\r\nab\r\n'
same "a built file with carriage returns: the lines do not match"
built 'ab'
same "a built file without a newline at the end"
built 'metrics\ncapkg\nspaced\n\n'
same "an empty line in the built file"
: > "$HS_CAPABILITIES_FILE"
same "an empty built file"
rm -f "$HS_CAPABILITIES_FILE"
machine 'capabilities = ["metrics"]\n';             same "one part switched on"
machine 'capabilities = []\n';                      same "none switched on"
machine 'capabilities = "metrics"\n';               same "a single text instead of a list"
machine 'capabilities = "ab\\nmetrics"\n';          same "a text with a line break: each line counts"
machine 'capabilities = ["metrics", 5, true, "ab"]\n'; same "other kinds of values in the list"
machine 'capabilities = true\n';                    same "a flag"
machine 'capabilities = ["metrics"]\r\nhostName = "hs"\r\n'; same "a file saved on Windows"
machine 'capabilities = ["metrics"\n';              same "a file that does not parse"
machine 'hostName = "hs"\n';                        same "no key capabilities"
machine ''; same "an empty machine.toml"
rm -f "$HS_MACHINE_FILE"; same "no machine.toml"
printf '\xff\xfe' > "$HS_MACHINE_FILE"; same "a machine.toml that is not UTF-8"
machine 'capabilities = ["metrics", "ab"]\n'
mv "$HS_PACKAGES_DIR" "$WORK/gone"
same "the folder of parts is not there"
mv "$WORK/gone" "$HS_PACKAGES_DIR"
: > "$WORK/empty-file"; export HS_PACKAGES_DIR=$WORK/empty-file
same "the folder of parts is a file"
export HS_PACKAGES_DIR=

echo "-- the folders of a checkout and the installed packages (HS_REGISTRY)"
unset HS_PACKAGES_DIR
export HS_REGISTRY=$WORK/tree/lib/registry.tsv
mkdir -p "$WORK/tree/lib"; : > "$HS_REGISTRY"
part "$WORK/capabilities" first no 'name = "x"\n'
part "$WORK/packages" first yes
part "$WORK/capabilities" both-roots yes
part "$WORK/packages" both-roots yes
part "$WORK/capabilities" only-cap yes
part "$WORK/packages" only-pkg yes
part "$HS_STATE_DIR/packages/current" installed no '' 'kind = "capability"\nmodule = "m.nix"\n'
part "$HS_STATE_DIR/packages/current" only-cap yes
machine 'capabilities = ["first", "both-roots", "only-cap", "only-pkg", "installed"]\n'
rm -f "$HS_CAPABILITIES_FILE"
same "capabilities, then packages, then the installed ones; the first folder of a name that brings a module counts"
built 'both-roots\n'
same "one of them is built"
rm -rf "$WORK/capabilities"
same "no capabilities folder"
rm -rf "$HS_STATE_DIR/packages"
same "no installed packages"
rm -rf "$WORK/packages"
same "no packages folder"

echo "-- the words of the call"
check_eq "extra words after --pending are ignored" "$(answer bash --pending extra)" "$(answer rust --pending extra)"
check_eq "no word is a usage error" "$(answer bash)" "$(answer rust)"
check_eq "another word is a usage error" "$(answer bash --bogus)" "$(answer rust --bogus)"
finish

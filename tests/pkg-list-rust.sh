#!/usr/bin/env bash
# hs sys pkg list: the Rust operation (rust:pkg, hobnix_core::ops "pkg list") and `pkg.sh --list` side by side, on the same package trees, the
# same installed.toml. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the row does not promise it:
#   - the text on stderr (python prints a traceback, the program a sentence with "hobnix: " before it); only that both stop with the same code;
#   - a package.toml or installed.toml that is not UTF-8 (the script stops, the program stops for the manifest and reads the record as missing);
#   - the tree of the checkout: the script finds it from its own place, the program from HS_SCRIPTS; both are given HS_PACKAGES_ROOT here.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NIXOS_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts
mkdir -p "$HS_STATE_DIR/packages/current" "$HS_PACKAGES_ROOT/packages" "$HS_PACKAGES_ROOT/capabilities"

answer() {   # answer <tool>: stdout, then the exit code
  if [ "$1" = bash ]; then bash "$root/scripts/pkg.sh" --list 2>/dev/null </dev/null; else "$bin" pkg --list 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust)"; }
pkg() {   # pkg <folder of the tree> <name> <package.toml text>
  mkdir -p "$1/$2"; printf '%b' "$3" > "$1/$2/package.toml"
}
tree=$HS_PACKAGES_ROOT
current=$HS_STATE_DIR/packages/current

echo "-- no packages"
same "an empty tree"

echo "-- the three folders, in their order"
pkg "$tree/packages" jellyfin 'name = "jellyfin"\nkind = "recipe"\nversion = "1.2.3"\ntitle = "Jellyfin"\n'
pkg "$tree/packages" arr 'name = "arr"\nkind = "recipe"\nversion = "0.1.0"\naudience = "personal"\n'
pkg "$tree/capabilities" games 'name = "games"\nkind = "extension"\nversion = "2.0.0"\ntitle = "Spiele: Ärger"\n'
pkg "$current" zeta 'name = "zeta"\nkind = "recipe"\nversion = "3.0.0"\ntitle = "from a repository"\n'
pkg "$current" alpha 'name = "alpha"\nkind = "extension"\nversion = "0.0.1"\n'
same "recipes, extensions, installed ones; each folder sorted by name"
mkdir -p "$tree/packages/no-manifest"; : > "$tree/packages/afile"
ln -s jellyfin "$tree/packages/linked"
same "a folder without package.toml, a file, a link to a folder (listed twice)"
rm -f "$tree/packages/linked" "$tree/packages/afile"
pkg "$tree/packages" B 'name = "B"\nkind = "recipe"\nversion = "1"\n'
pkg "$tree/packages" a-b 'name = "a-b"\nkind = "recipe"\nversion = "1"\n'
pkg "$tree/packages" ab 'name = "ab"\nkind = "recipe"\nversion = "1"\n'
same "names sorted by bytes, an upper case one first"

echo "-- what was applied"
mkdir -p "$HS_STATE_DIR/packages"
printf '[package.jellyfin]\nversion = "1.0.0"\napplied = "1.0.0"\nrepo = "official"\n\n[package.games]\nversion = "2.0.0"\n' > "$HS_STATE_DIR/packages/installed.toml"
same "an installed.toml"
printf '[package.jellyfin]\napplied = "x"\n' > "$HS_STATE_DIR/packages/installed.toml"
same "an entry without a version is -"
printf '[package\n' > "$HS_STATE_DIR/packages/installed.toml"
same "an installed.toml that does not parse says nothing"
printf 'x = 1\n' > "$HS_STATE_DIR/packages/installed.toml"
same "an installed.toml without packages"
printf '[package.jellyfin]\nversion = 3\n' > "$HS_STATE_DIR/packages/installed.toml"
check_eq "an applied version that is no text stops the list with the same code" "$(answer bash | tail -n 1)" "$(answer rust | tail -n 1)"
rm -f "$HS_STATE_DIR/packages/installed.toml"
same "no installed.toml"

echo "-- fields"
pkg "$tree/packages" odd 'name = "odd"\nkind = "recipe"\nversion = "1"\ntitle = ""\naudience = "personal"\n'
same "an empty title"
pkg "$tree/packages" quote 'name = "quote"\nkind = "recipe"\nversion = "1"\ntitle = "a \\"q\\" b"\n'
same "a quoted word in a title"
pkg "$tree/packages" multi 'name = "multi"\nkind = "recipe"\nversion = "1"\ntitle = """\nline"""\n'
same "a title with a line break"
pkg "$tree/packages" other-name 'name = "other"\nkind = "recipe"\nversion = "1"\n'
same "a name that is not the folder name is listed as it is"

echo "-- a manifest the list cannot take"
code() { answer "$1" | tail -n 1; }
for bad in 'kind = "recipe"\nversion = "1"\n' 'name = "bad"\nversion = "1"\n' 'name = "bad"\nkind = "recipe"\n' 'name = [\n' ''; do
  pkg "$tree/capabilities" bad "$bad"
  same "stops with the same output and code: $(printf '%b' "$bad" | head -c 40 | tr '\n' '|')"
done
# a field that is no text: python joins the lines one by one, so it prints those before the bad one and stops; the program prints none
# (a bug of today that is not kept). Only the code is compared.
for bad in 'name = "bad"\nkind = "recipe"\nversion = 1\n' 'name = "bad"\nkind = "recipe"\nversion = "1"\ntitle = 5\n' \
           'name = "bad"\nkind = "recipe"\nversion = "1"\naudience = true\n'; do
  pkg "$tree/capabilities" bad "$bad"
  check_eq "stops with the same code: $(printf '%b' "$bad" | tail -n 1)" "$(code bash)" "$(code rust)"
done
rm -rf "$tree/capabilities/bad"
same "and the list is back when it is gone"

echo "-- the folders are not there"
rm -rf "$tree/packages" "$current"
same "no packages/ and no installed ones"
finish

#!/usr/bin/env bash
# hs sys recipes versions: the Rust operation (rust:recipes, hobnix_core::ops "recipes versions") and recipes-versions.sh side by side, on the
# same recipe folders and the same installed.toml. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the row does not promise it:
#   - the order of the names in another locale (both run with LC_ALL=C; a hardware step compares them on a server);
#   - an `applied` value that is not a text (the script prints Python's word for it, the program prints the TOML text);
#   - words after --versions: the script ignores them, the program refuses them (exit 1).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, off Linux or without python3 the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_REGISTRY HS_PACKAGES_ROOT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_RECIPES_DIR=$WORK/recipes HS_STATE_DIR=$WORK/state
mkdir -p "$HS_RECIPES_DIR" "$HS_STATE_DIR/packages"

recipe() {   # recipe <name> [package.toml text, printf %b]
  mkdir -p "$HS_RECIPES_DIR/$1"; : > "$HS_RECIPES_DIR/$1/run.sh"
  [ -z "${2:-}" ] || printf '%b' "$2" > "$HS_RECIPES_DIR/$1/package.toml"
  return 0
}
same() {   # same <what>
  local a b
  a=$(bash "$root/scripts/recipes-versions.sh" --list 2>/dev/null </dev/null; echo "rc=$?")
  b=$("$bin" recipes --versions 2>/dev/null </dev/null; echo "rc=$?")
  check_eq "$1" "$a" "$b"
  [ "$a" = "$b" ] || { printf '%s\n--\n%s\n' "$a" "$b" | head -20; }
}

echo "-- no installed.toml"
recipe plain
recipe cur 'version = "1.0"\n'
recipe upd 'version = "1.1"\n'
recipe noversion 'title = "x"\n'
recipe open 'version = "1.0\n'
recipe empty 'version = ""\n'
recipe spaced 'versions = "9"\nversion   =   "2.0" # c\nversion = "3.0"\n'
recipe crlf 'version = "4.0"\r\n'
recipe tabbed 'version\t= "5.0"\n'
same "versions offered, none applied"

echo "-- with installed.toml"
cat > "$HS_STATE_DIR/packages/installed.toml" <<'TOML'
[package.cur]
version = "1.0"
applied = "1.0"

[package.upd]
applied = "1.0"

[package.spaced]
applied = "2.0"

[package.crlf]
applied = "4.0"

[package.empty]
applied = "x"

[package.noversion]
applied = "1"

[package.other]
version = "7"
TOML
same "applied versions"
printf '[package.cur\nbroken\n' > "$HS_STATE_DIR/packages/installed.toml"
same "installed.toml that does not parse"
printf '[package.cur]\napplied = ""\n' > "$HS_STATE_DIR/packages/installed.toml"
same "an empty applied version"

check_eq "words after --versions are refused" 1 "$("$bin" recipes --versions x >/dev/null 2>&1; echo $?)"
finish

#!/usr/bin/env bash
# hs pkg updates: the Rust operation (hobnix_core::ops "pkg updates", `hobnix pkg --updates`) and `pkg.sh --updates` (python) side by side, on the same signed
# indexes (made here with a throwaway key), release tags of a local git repository and installed.toml. The contract of the row is stdout and
# the exit code: both must be the same, byte for byte, with and without --waits. A repository that does not verify offers nothing in both.
# Not compared, because the row does not promise it: the text on stderr; a field of an index entry that is no text (python prints the lines before
# it, the program none; only the code is compared); an entry of a tag repository whose version is a float or a list; the white space of a
# requires_core other than the ASCII one.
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
have git || { skip "needs git"; finish; exit 0; }
have ssh-keygen || { skip "needs ssh-keygen"; finish; exit 0; }
unset HOBNIX_LOG HS_CALLER HS_UNIT HS_NIXOS_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts HS_SETTINGS_DIR=$WORK/settings
pk=$HS_STATE_DIR/packages
mkdir -p "$pk" "$HS_PACKAGES_ROOT/config/trusted-keys" "$HS_SETTINGS_DIR"
ssh-keygen -q -t ed25519 -N '' -f "$WORK/good" -C ci >/dev/null
ssh-keygen -q -t ed25519 -N '' -f "$WORK/evil" -C ci >/dev/null
signers() {   # signers <file> <key> <namespaces>
  printf 'ci@test namespaces="%s" %s\n' "$3" "$(cut -d' ' -f1,2 "$2.pub")" > "$1"
}
signers "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers" "$WORK/good" hobnix-index

answer() {   # answer <tool> [--waits]: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then bash "$root/scripts/pkg.sh" --updates "$@" 2>/dev/null </dev/null; else "$bin" pkg --updates "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust)"; check_eq "$1 (--waits)" "$(answer bash --waits)" "$(answer rust --waits)"; }
write() { printf '%b' "$2" > "$1"; }
commit=$(printf 'a%.0s' $(seq 1 40)); tree=sha256:$(printf 'b%.0s' $(seq 1 64))

entry() {   # entry <version> [yanked] [kind]
  printf '{"kind":"%s","version":"%s","commit":"%s","tree":"%s","requires_core":">=1","path":"recipes/x","yanked":%s,"core":false,"needs":[],"meta":{"title":"T"}}' \
    "${3:-recipe}" "$1" "$commit" "$tree" "${2:-false}"
}
index() {   # index <file> <repo> <name:entry>...: an index document
  local file=$1 repo=$2 body="" first=1; shift 2
  for e in "$@"; do [ $first = 1 ] || body+=,; first=0; body+="\"${e%%:*}\":${e#*:}"; done
  printf '{"format":1,"serial":3,"generated":"2026-12-01T00:00:00Z","expires":"2026-12-20T00:00:00Z","repo":"%s","packages":{%s}}' "$repo" "$body" > "$file"
}
sign() {   # sign <file> <key> [namespace]
  rm -f "$1.sig"; ssh-keygen -q -Y sign -f "$2" -n "${3:-hobnix-index}" "$1" 2>/dev/null
}
live=$pk/index/official/live
publish() {   # publish <repo> <folder> <key> <name:entry>...
  local repo=$1 dir=$2 key=$3; shift 3
  mkdir -p "$dir"; index "$dir/index.json" "$repo" "$@"; sign "$dir/index.json" "$key"
}
write "$HS_PACKAGES_ROOT/config/package-repos.toml" '[[repo]]\nname = "official"\nurl = "https://x/official"\nindex = "https://x/index.json"\n'


pkg() {   # pkg <folder of the tree> <name> <version>
  mkdir -p "$1/$2"; printf 'name = "%s"\nkind = "recipe"\nversion = "%s"\n' "$2" "$3" > "$1/$2/package.toml"
}
inst() {   # inst <name> <version> [repo]
  printf '[package.%s]\nversion = "%s"\n' "$1" "$2"; [ -z "${3:-}" ] || printf 'repo = "%s"\n' "$3"; echo
}
level() {   # entry <version> <requires_core> [extra json]
  printf '{"kind":"recipe","version":"%s","commit":"%s","tree":"%s","requires_core":"%s","path":"recipes/x","yanked":%s,"core":false,"needs":[],"meta":{"title":"T"}%s}' \
    "$1" "$commit" "$tree" "$2" "${4:-false}" "${3:-}"
}
echo "-- packages of the tree"
same "nothing installed, no tree"
pkg "$HS_PACKAGES_ROOT/packages" a 1.2.0; pkg "$HS_PACKAGES_ROOT/packages" b 1.10.0; pkg "$HS_PACKAGES_ROOT/packages" c 2.0
pkg "$HS_PACKAGES_ROOT/capabilities" d 1.0.0; pkg "$HS_PACKAGES_ROOT/packages" e 3.0.0
{ inst a 1.1.0; inst b 1.9.0; inst c 2.0.0; inst d 1.0.0; inst e 4.0.0; } > "$pk/installed.toml"
same "newer, numeric order (1.10 over 1.9), a shorter version below a longer one, equal, older"
{ inst a 1.1.0; } > "$pk/installed.toml"
same "a package that was never applied is no update"
rm -f "$pk/installed.toml"

echo "-- packages from a repository"
write "$HS_PACKAGES_ROOT/config/package-repos.toml" '[[repo]]\nname = "official"\nurl = "https://x/official"\nindex = "https://x/index.json"\n'
live=$pk/index/official/live
publish official "$live" "$WORK/good" "zoraxy:$(level 1.2.0 '>=1')" "arr:$(level 0.3.0 '>=1' '' true)" "ntfy:$(level 2.0.0 '>=1')" "far:$(level 5.0.0 '>=99')" "old:$(level 4.0.0 '>=1' ',"requires_core_max":5')" "nix:$(level 2.0.0 '>=1' ',"requires_nix_api":2')" "big:$(level 2.0.0 '>=99999999999999999999999')"
{ inst zoraxy 1.0.0 official; inst arr 0.1.0 official; inst ntfy 2.0.0 official; inst far 1.0.0 official; inst old 3.0.0 official; inst nix 1.0.0 official; inst big 1.0.0 official; inst gone 1.0.0 official; inst other 0.1.0 elsewhere; } > "$pk/installed.toml"
same "newer, withdrawn, equal; waits for the core, for a release up to a lower level, for the Nix level (1 here), for a huge level; a package the index lacks; another repository"
mkdir -p "$HS_PACKAGES_ROOT/capabilities"; printf '2\n' > "$HS_PACKAGES_ROOT/capabilities/nix-api-level"
same "with the Nix interface at 2 the nix package no longer waits"
rm -f "$HS_PACKAGES_ROOT/capabilities/nix-api-level"
publish official "$live" "$WORK/good" "zoraxy:$(level 1.2 '>=1')"
same "an index that does not validate offers nothing"
publish official "$live" "$WORK/good" "zoraxy:$(level 1.2.0 '>=1')"
sign "$live/index.json" "$WORK/evil"
same "an index signed by a key that is not trusted offers nothing"
sign "$live/index.json" "$WORK/good"
{ inst zoraxy 1.0.0 official; printf '[package.bad]\nrepo = "official"\n\n'; } > "$pk/installed.toml"
check_eq "an installed package of a repository without a version stops with the same code" "$(answer bash | tail -n 1)" "$(answer rust | tail -n 1)"
{ inst zoraxy 1.x.0 official; } > "$pk/installed.toml"
check_eq "a version that is no number stops with the same code" "$(answer bash | tail -n 1)" "$(answer rust | tail -n 1)"

echo "-- hs pkg updates hands the lines to the program first"
{ inst zoraxy 1.0.0 official; inst far 1.0.0 official; } > "$pk/installed.toml"
publish official "$live" "$WORK/good" "zoraxy:$(level 1.2.0 '>=1')" "far:$(level 5.0.0 '>=99')"
shown() {   # shown <HOBNIX_BIN>: what the table of the user row says, and its code
  HOBNIX_BIN=$1 bash "$root/scripts/pkg.sh" updates 2>&1 </dev/null; echo "rc=$?"
}
check_eq "the table is the same with the program and without it" "$(shown /nonexistent)" "$(shown "$bin")"
printf '#!/bin/sh\nexit 101\n' > "$WORK/panics"; chmod +x "$WORK/panics"
check_eq "a program that panics (101) leaves the answer to the script" "$(shown /nonexistent)" "$(shown "$WORK/panics")"
printf '#!/bin/sh\nexit 1\n' > "$WORK/refuses"; chmod +x "$WORK/refuses"
check_eq "a program that refuses (1) has the last word" "rc=1" "$(shown "$WORK/refuses" | tail -n 1)"
finish

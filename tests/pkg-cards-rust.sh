#!/usr/bin/env bash
# hs sys pkg cards: the Rust operation (hobnix_core::ops "pkg cards", `hobnix pkg --cards`) and `pkg.sh --cards` (python) side by side, on the same
# signed index, a real git clone with the package folders at the pinned commit, and a repository of signed release tags. The contract is stdout and the
# exit code: both must be the same, byte for byte. Each scenario runs four times from an empty index-cache: python then rust (rust reads the folders python
# wrote), rust then python (python reads the folders rust wrote); the files, their modes and the markers the two leave behind must be the same too.
# Not compared: the text on stderr; a package.toml that tomllib (python 3.12, TOML 1.0) and the toml crate (TOML 1.1) read differently; a `verified` day
# with a non-ASCII digit (python's \d takes it, the program does not: it gives -, and only a signed official index could carry it).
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
have python3 || { skip "needs python3"; finish; exit 0; }
unset HOBNIX_LOG HS_CALLER HS_UNIT HS_NIXOS_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts HS_SETTINGS_DIR=$WORK/settings
pk=$HS_STATE_DIR/packages
mkdir -p "$pk" "$HS_PACKAGES_ROOT/config/trusted-keys" "$HS_SETTINGS_DIR"
ssh-keygen -q -t ed25519 -N '' -f "$WORK/good" -C ci >/dev/null
signers() {   # signers <file> <key> <namespaces>
  printf 'ci@test namespaces="%s" %s\n' "$3" "$(cut -d' ' -f1,2 "$2.pub")" > "$1"
}
signers "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers" "$WORK/good" hobnix-index
printf '[[repo]]\nname = "official"\nurl = "https://x/official"\nindex = "https://x/index.json"\n' > "$HS_PACKAGES_ROOT/config/package-repos.toml"

# the clone: one commit with all package folders
R=$pk/repos/official; mkdir -p "$R/recipes"
git -C "$R" init -q . && git -C "$R" config user.email t@t && git -C "$R" config user.name t && git -C "$R" config commit.gpgsign false
pkgdir() {   # pkgdir <folder> <package.toml text, %b> : a folder with a manifest (and a script, executable)
  mkdir -p "$R/recipes/$1"; [ -z "${2-}" ] || printf '%b' "$2" > "$R/recipes/$1/package.toml"
  printf '#!/bin/sh\n' > "$R/recipes/$1/run.sh"; chmod +x "$R/recipes/$1/run.sh"
}
pkgdir a 'name = "a"\nkind = "recipe"\ncategory = "media"\nicon = "ph:film-strip"\nneeds = ["docker", "share"]\n\n[app.uses]\nram_mb = 2048\ndisk_gb = 0\n'
pkgdir b 'name = "b"\nkind = "recipe"\nicon = "logo.svg"\nneeds = ["Bad"]\nuses = ["gpu"]\n\n[app.uses]\nram_mb = true\ndisk_gb = 10000001\n'
pkgdir c 'name = "c"\nkind = "recipe"\ncategory = "tools"\n'
pkgdir d 'name = "d"\nkind = "recipe"\ncategory = "tools"\n'
pkgdir e 'name = \n'
pkgdir f ''
pkgdir h 'name = "h"\nkind = "extension"\ncategory = "Bad Category"\nicon = "ph:a--b"\n[app.uses]\ngpu = true\nram_mb = 512\n'
mkdir -p "$R/recipes/sub/deep"; printf 'x\n' > "$R/recipes/sub/deep/file"
git -C "$R" add -A && git -C "$R" commit -q -m one
commit=$(git -C "$R" rev-parse HEAD)
treehash() {   # treehash <folder in the clone>: what `pkg index build` hashes (tree_hash of the checkout folder)
  python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import pkg_index; print(pkg_index.tree_hash(sys.argv[2]))' "$root/scripts/lib" "$R/$1"
}
entry() {   # entry <folder> [tree] [verified json]
  printf '{"kind":"recipe","version":"1.0.0","commit":"%s","tree":"%s","requires_core":">=1","path":"recipes/%s","yanked":false,"core":false,"needs":[],"meta":{"title":"T"}%s}' \
    "${4:-$commit}" "${2:-$(treehash "recipes/$1")}" "$1" "${3:+,\"verified\":$3}"
}
index() {   # index <file> <repo> <name:entry>...
  local file=$1 repo=$2 body="" first=1; shift 2
  for e in "$@"; do [ $first = 1 ] || body+=,; first=0; body+="\"${e%%:*}\":${e#*:}"; done
  printf '{"format":1,"serial":3,"generated":"2026-12-01T00:00:00Z","expires":"2026-12-20T00:00:00Z","repo":"%s","packages":{%s}}' "$repo" "$body" > "$file"
}
live=$pk/index/official/live
publish() {   # publish <name:entry>...
  mkdir -p "$live"; index "$live/index.json" official "$@"; rm -f "$live/index.json.sig"
  ssh-keygen -q -Y sign -f "$WORK/good" -n hobnix-index "$live/index.json" 2>/dev/null
}
answer() {   # answer <tool>: stdout, then the exit code
  if [ "$1" = bash ]; then bash "$root/scripts/pkg.sh" --cards 2>/dev/null </dev/null; else "$bin" pkg --cards 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
kept() { (cd "$pk/index-cache" 2>/dev/null && find . -name '.tmp-*' -prune -o -printf '%y %m %P\n' | sort) || true; }
same() {   # same <what>: both ways round, from an empty cache each time
  local py rs cold_rs warm_py k_py k_rs
  rm -rf "$pk/index-cache"; py=$(answer bash); k_py=$(kept); rs=$(answer rust)
  rm -rf "$pk/index-cache"; cold_rs=$(answer rust); k_rs=$(kept); warm_py=$(answer bash)
  check_eq "$1" "$py" "$rs"
  check_eq "$1 (rust writes the cache first)" "$py" "$cold_rs"
  check_eq "$1 (python reads what rust wrote)" "$py" "$warm_py"
  check_eq "$1 (the folders, modes and markers they keep)" "$k_py" "$k_rs"
}

echo "-- nothing fetched yet"
rm -rf "$pk/index"; same "no index: no line"
echo "-- the index packages"
unfetchable=$pk/index/official/unfetchable.json
publish "a:$(entry a '' '"2026-11-30"')" "b:$(entry b)" "c:$(entry c "sha256:$(printf '0%.0s' $(seq 1 64))")" "d:$(entry d)" "e:$(entry e)" "f:$(entry f)" \
  "g:$(entry a '' '' "$(printf 'c%.0s' $(seq 1 40))")" "h:$(entry h '' '"yesterday"')"
same "a full manifest and a day; icon file, bad needs, bad sizes; a tree that does not match; no manifest; a commit the clone lacks; a bad day"
printf '{"d":["%s","the server said no"]}' "$commit" > "$unfetchable"
same "a package whose commit could not be fetched shows - and ?"
rm -f "$unfetchable"
publish "a:$(entry a '' '"2026-11-30"')" "x/../y:$(entry a)"
same "a package name that is no path"
publish "i:$(entry sub/deep)" "j:$(entry a '' '"2026-1-30"')" "k:$(entry a '' '1')"
same "a path without a manifest, a day in the wrong shape, a day that is no text"
chmod -R u+w "$pk/index-cache" 2>/dev/null; rm -rf "$pk/index-cache"
echo "-- a kept folder"
publish "a:$(entry a)"
rm -rf "$pk/index-cache"; answer bash >/dev/null; folder=$(find "$pk/index-cache" -mindepth 2 -maxdepth 2 -type d | head -n 1)
chmod -R u+w "$folder"; printf 'tampered\n' > "$folder/pkg/package.toml"; chmod -R u-w "$folder"
check_eq "a kept folder is trusted by its marker in both, also when its content was changed afterwards" "$(answer bash)" "$(answer rust)"
echo "-- a repository of release tags"
T=$WORK/team-git; mkdir -p "$T/demo"
git -C "$T" init -q . && git -C "$T" config user.email t@t && git -C "$T" config user.name t && git -C "$T" config commit.gpgsign false
printf 'name = "demo"\nkind = "recipe"\ncategory = "tools"\nicon = "ph:cube"\nneeds = ["tailscale"]\n' > "$T/demo/package.toml"
printf '[package.demo]\nkind = "recipe"\nversion = "1.0.0"\npath = "demo"\nverified = "2026-11-30"\n' > "$T/index.toml"
git -C "$T" add -A && git -C "$T" commit -q -m one
git -C "$T" -c gpg.format=ssh -c user.signingkey="$WORK/good" tag -s -m v1.0.0 v1.0.0
rm -rf "$pk/index"; cp -R "$T" "$pk/repos/team"; mkdir -p "$pk/keys"
printf '[[repo]]\nname = "team"\nurl = "/srv/team"\n' > "$pk/repos.toml"
signers "$pk/keys/team.signers" "$WORK/good" git
same "a package of release tags is read with git show at its verified tag; its day is not passed on"
rm "$pk/keys/team.signers"; same "no key: the repository offers nothing"
finish

#!/usr/bin/env bash
# hs sys pkg capabilities: the Rust operation (hobnix_core::ops "pkg capabilities", `hobnix pkg --capabilities`) and `pkg.sh --capabilities` (python) side
# by side, on the same signed index, a real git clone with the package folders at the pinned commit, copies in current/ and installed.toml. The contract of
# the row is stdout and the exit code: both must be the same, byte for byte. Each case starts from an empty index-cache.
# Not compared: the text on stderr; repositories of release tags (pkg-available-rust.sh compares their catalog, pkg-cards-rust.sh the read of a
# manifest at a tag).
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
printf 'ci@test namespaces="hobnix-index" %s\n' "$(cut -d' ' -f1,2 "$WORK/good.pub")" > "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers"
printf '[[repo]]\nname = "official"\nurl = "https://x/official"\nindex = "https://x/index.json"\n' > "$HS_PACKAGES_ROOT/config/package-repos.toml"

R=$pk/repos/official; mkdir -p "$R/capabilities"
git -C "$R" init -q . && git -C "$R" config user.email t@t && git -C "$R" config user.name t && git -C "$R" config commit.gpgsign false
pkgdir() {   # pkgdir <folder> [package.toml text, %b]
  mkdir -p "$R/capabilities/$1"; printf 'x\n' > "$R/capabilities/$1/module.nix"
  [ -z "${2-}" ] || printf '%b' "$2" > "$R/capabilities/$1/package.toml"
}
pkgdir a 'name = "a"\ntype = "feature"\nrequires = ["b", "c"]\ntitle = "from the manifest"\n'
pkgdir b 'name = "b"\ntype = "provider"\nrequires = ["Bad", 5, "a-1"]\ntitle = "tab\\there"\n'
pkgdir c 'name = "c"\ntype = "other"\nrequires = "b"\n'
pkgdir d 'name = \n'
pkgdir e ''
pkgdir g 'name = "g"\ntype = "feature"\n'
git -C "$R" add -A && git -C "$R" commit -q -m one
commit=$(git -C "$R" rev-parse HEAD)
treehash() { python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import pkg_index; print(pkg_index.tree_hash(sys.argv[2]))' "$root/scripts/lib" "$R/$1"; }
entry() {   # entry <folder> [version] [title] [kind] [tree]
  printf '{"kind":"%s","version":"%s","commit":"%s","tree":"%s","requires_core":">=1","path":"capabilities/%s","yanked":false,"core":false,"needs":[],"meta":{"title":"%s"}}' \
    "${4:-capability}" "${2:-1.0.0}" "$commit" "${5:-$(treehash "capabilities/$1")}" "$1" "${3-T}"
}
live=$pk/index/official/live
publish() {   # publish <name:entry>...
  local body="" first=1 e
  for e in "$@"; do [ $first = 1 ] || body+=,; first=0; body+="\"${e%%:*}\":${e#*:}"; done
  mkdir -p "$live"
  printf '{"format":1,"serial":3,"generated":"2026-12-01T00:00:00Z","expires":"2026-12-20T00:00:00Z","repo":"official","packages":{%s}}' "$body" > "$live/index.json"
  rm -f "$live/index.json.sig"; ssh-keygen -q -Y sign -f "$WORK/good" -n hobnix-index "$live/index.json" 2>/dev/null
}
answer() {   # answer <tool>: stdout, then the exit code
  chmod -R u+w "$pk/index-cache" 2>/dev/null; rm -rf "$pk/index-cache"
  if [ "$1" = bash ]; then bash "$root/scripts/pkg.sh" --capabilities 2>/dev/null </dev/null; else "$bin" pkg --capabilities 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust)"; }

echo "-- nothing fetched yet"
same "no index: no line"
echo "-- the capability packages of an index"
publish "a:$(entry a 1.0.0)" "b:$(entry b 2.0.0)" "c:$(entry c)" "d:$(entry d)" "e:$(entry e)" "f:$(entry a 1.0.0 T recipe)" \
  "g:$(entry g 1.0.0 T capability "sha256:$(printf '0%.0s' $(seq 1 64))")"
same "requires and type of the manifest; the title of the index; a broken or missing manifest; another kind; a tree that does not match"
check_eq "and the lines are there" 6 "$(answer rust | grep -c official)"
echo "-- installed"
mkdir -p "$pk/current/a" "$pk/current/b" "$pk/current/c" "$pk/current/e"
printf '[package.a]\nversion = "1.0.0"\n[package.b]\nversion = "1.0.0"\n[package.c]\nversion = "nightly"\n' > "$pk/installed.toml"
same "current, update, a version that is no number, a copy without a record"
printf '[package.b]\nversion = "3.0.0"\nrepo = "elsewhere"\n' > "$pk/installed.toml"
same "a newer copy of another repository"
echo "-- a commit that could not be fetched"
printf '{"a":["%s","the server said no"]}' "$commit" > "$pk/index/official/unfetchable.json"
same "the package is not offered"
rm "$pk/index/official/unfetchable.json"
finish

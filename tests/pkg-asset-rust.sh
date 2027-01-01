#!/usr/bin/env bash
# hs sys pkg asset <name> <file>: the Rust operation (hobnix_core::ops "pkg asset", `hobnix pkg --asset`) and `pkg.sh --asset` (python) side by
# side, on the same signed index and a real git clone. The contract is the bytes on stdout and the exit code: both must be the same, byte for byte.
# Not compared: the text on stderr. The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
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
pkgdir() {   # pkgdir <name> <icon> [screenshots toml list] [version]
  mkdir -p "$R/recipes/$1/shots"
  printf 'name = "%s"\nversion = "%s"\nkind = "recipe"\nicon = "%s"\nscreenshots = %s\n' "$1" "${4:-1.0.0}" "$2" "${3:-[]}" > "$R/recipes/$1/package.toml"
}
svg() { printf '<svg xmlns="http://www.w3.org/2000/svg">%s</svg>' "$2" > "$R/recipes/$1/icon.svg"; }
pkgdir good icon.svg '["shots/a.png", "shots/b.webp", "shots/big.png", "notes.txt", "gone.png", "shots/at.png", "shots/past.png"]'
svg good '<path fill="url(#g)" d="M0 0"/><a href="#x"/>'
printf '\211PNG\r\n\032\n\000\377' > "$R/recipes/good/shots/a.png"
printf 'RIFF\000\000\000\000WEBP' > "$R/recipes/good/shots/b.webp"
head -c 400000 /dev/zero > "$R/recipes/good/shots/big.png"
# the limits, exactly: a picture of 300 KiB is served, one byte more is not
head -c 307200 /dev/zero > "$R/recipes/good/shots/at.png"; head -c 307201 /dev/zero > "$R/recipes/good/shots/past.png"
printf 'x' > "$R/recipes/good/notes.txt"; printf 'secret' > "$R/recipes/good/other.png"
# one package per way an icon is refused, and two that only look alike
bad=('<script>x</script>' '<g onload="x"/>' '<set attributeName="a"/>' '<a href="javascript:x"/>' '<foreignObject/>' '<image href="https://x/a.png"/>'
     '<path fill="url( #g)"/>' '<path fill="url(&quot;#g&quot;)"/>' '<style>@import "a";</style>' '<desc>http://example.org/</desc>'
     '<desc>https://www.w3.org/1999/xlink</desc>' '<g data-on="1" tone = "2"/>')
for i in "${!bad[@]}"; do pkgdir "s$i" icon.svg; svg "s$i" "${bad[$i]}"; done
pkgdir large icon.svg; svg large "$(head -c 21000 /dev/zero | tr '\0' a)"
# an icon of exactly 20 KiB, and one a byte larger
svg_of() { pkgdir "$1" icon.svg; local bare; svg "$1" ''; bare=$(wc -c < "$R/recipes/$1/icon.svg"); svg "$1" "$(head -c $(($2 - bare)) /dev/zero | tr '\0' a)"; }
svg_of iconat 20480; svg_of iconpast 20481
pkgdir named logo.png '[]'; printf 'x' > "$R/recipes/named/logo.png"
pkgdir ph ph:cube; pkgdir other icon.svg '[]' 2.0.0; svg other ok
git -C "$R" add -A && git -C "$R" commit -q -m one
commit=$(git -C "$R" rev-parse HEAD)
entry() {   # entry <name> [requires_core] [yanked] [tree]
  local tree; tree=${4:-$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import pkg_index; print(pkg_index.tree_hash(sys.argv[2]))' "$root/scripts/lib" "$R/recipes/$1")}
  printf '"%s":{"kind":"recipe","version":"1.0.0","commit":"%s","tree":"%s","requires_core":"%s","path":"recipes/%s","yanked":%s,"core":false,"needs":[],"meta":{"title":"T"}}' \
    "$1" "$commit" "$tree" "${2:->=1}" "$1" "${3:-false}"
}
live=$pk/index/official/live
publish() {   # publish <entry>...
  local IFS=,; mkdir -p "$live"
  printf '{"format":1,"serial":3,"generated":"2026-12-01T00:00:00Z","expires":"2026-12-20T00:00:00Z","repo":"official","packages":{%s}}' "$*" > "$live/index.json"
  rm -f "$live/index.json.sig"; ssh-keygen -q -Y sign -f "$WORK/good" -n hobnix-index "$live/index.json" 2>/dev/null
}
answer() {   # answer <tool> <words...>: the checksum of stdout, then the exit code
  local tool=$1 rc=0; shift
  rm -rf "$pk/index-cache" 2>/dev/null || { chmod -R u+w "$pk/index-cache"; rm -rf "$pk/index-cache"; }
  if [ "$tool" = bash ]; then bash "$root/scripts/pkg.sh" --asset "$@" >"$WORK/out" 2>/dev/null </dev/null || rc=$?
  else "$bin" pkg --asset "$@" >"$WORK/out" 2>/dev/null </dev/null || rc=$?; fi
  echo "$(cksum < "$WORK/out") rc=$rc"
}
same() { check_eq "$1" "$(answer bash "${@:2}")" "$(answer rust "${@:2}")"; }

echo "-- nothing fetched yet"
same "no index: refused" good icon.svg
entries=("$(entry good)" "$(entry large)" "$(entry named)" "$(entry ph)" "$(entry other)" "$(entry iconat)" "$(entry iconpast)")
for i in "${!bad[@]}"; do entries+=("$(entry "s$i")"); done
publish "${entries[@]}"
echo "-- the files"
for f in icon.svg shots/a.png shots/b.webp; do
  same "$f" good "$f"
  check_eq "$f is served" no "$(case "$(answer rust good "$f")" in *" rc=0") echo no ;; *) echo yes ;; esac)"
done
for f in shots/big.png notes.txt gone.png other.png package.toml ../good/icon.svg ''; do same "refused: '$f'" good "$f"; done
same "with the repository" good icon.svg --repo official
same "another repository" good icon.svg --repo team
same "no such package" nothing icon.svg
for i in "${!bad[@]}"; do same "icon: ${bad[$i]}" "s$i" icon.svg; done
same "an icon over 20 KiB" large icon.svg
echo "-- the limits"
at_limit() {   # at_limit <what> <served: yes|no> <name> <file>: the same answer from both, and the one expected
  same "$1" "$3" "$4"
  check_eq "$1: served" "$2" "$(case "$(answer rust "$3" "$4")" in *" rc=0") echo yes ;; *) echo no ;; esac)"
}
at_limit "an icon of 20480 bytes" yes iconat icon.svg
at_limit "an icon of 20481 bytes" no iconpast icon.svg
at_limit "a picture of 307200 bytes" yes good shots/at.png
at_limit "a picture of 307201 bytes" no good shots/past.png
same "an icon that is no svg" named logo.png
same "a Phosphor name is no file" ph ph:cube
same "a manifest that does not match the index" other icon.svg
echo "-- the index refuses"
publish "$(entry good '>=999')"; same "needs a newer core" good icon.svg
publish "$(entry good '>=1' true)"; same "withdrawn" good icon.svg
publish "$(entry good '>=1' false "sha256:$(printf '0%.0s' $(seq 1 64))")"; same "a tree that does not match" good icon.svg
finish

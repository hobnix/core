#!/usr/bin/env bash
# hs sys pkg show <name>: the Rust operation (hobnix_core::ops "pkg show", `hobnix pkg --show`) and `pkg.sh --show` (python) side by side, on the
# same signed index and a repository of signed release tags. The contract is stdout and the exit code: both must be the same, byte for byte.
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

export HS_CAPABILITIES_FILE=$WORK/etc-capabilities HS_ETC_DIR=$WORK/etc
printf 'backup\n' > "$HS_CAPABILITIES_FILE"; mkdir -p "$HS_STATE_DIR"; printf 'vps\n' > "$HS_STATE_DIR/capabilities-on"
# the clone: one commit with all package folders
R=$pk/repos/official; mkdir -p "$R/recipes"
git -C "$R" init -q . && git -C "$R" config user.email t@t && git -C "$R" config user.name t && git -C "$R" config commit.gpgsign false
pkgdir() {   # pkgdir <name> <more package.toml, %b> [kind]
  mkdir -p "$R/recipes/$1"; printf 'name = "%s"\nversion = "1.0.0"\nkind = "%s"\n%b' "$1" "${3:-recipe}" "$2" > "$R/recipes/$1/package.toml"
}
pkgdir plain ''
pkgdir full 'title = "Full  app"\ndescription = "one\\ntwo"\ndescription_de = "eins"\naudience = "personal"\nrequires_core = ">=1"\nicon = "ph:cube"\ncategory = "media"\napp_version = "2.0"\nupstream = "https://x"\nneeds = ["docker"]\nrequires = ["backup"]\ninput = "usb"\nscreenshots = ["a.png", "b.webp"]\nask = [{key = "k", label = "L  l", type = "choice", choices = ["a", "b"], default = 0, when = "x"}, {key = "n"}]\n[app]\ninstances = true\nhealth = {url = "/"}\n[app.uses]\nram_mb = 2048\ndisk_gb = 0\nports = [80, 443]\ngpu = true\n[app.routes]\ndefault = "web"\nweb = {port = 80, scheme = "https", exposure = "public-ok"}\nadmin = {port = 81}\n'
pkgdir cap 'module = "m.nix"\n' capability
pkgdir ext '' extension
printf '[web.page]\nrequires = "games"\ntabs = [{id = "a", requires = "backup"}, {id = "b", requires = "vps"}, {id = "c", requires = "gone"}]\nstate = {requires = "gone"}\n[[web.actions]]\nrequires = "demo"\n[[health]]\nrequires = "off"\n[[health]]\nrequires = "ntfy"\n' > "$R/recipes/ext/capability.toml"
pkgdir slots '[[health]]\nrequires = "plain"\n'
pkgdir broken ''; printf 'name = \n' > "$R/recipes/broken/package.toml"
pkgdir odd 'title = 1\nneeds = []\n'
pkgdir breaks 'requires = ["a\\nforged\\tneeds"]\n[web.page]\nrequires = "b\\nforged\\tslot"\n'
git -C "$R" add -A && git -C "$R" commit -q -m one
commit=$(git -C "$R" rev-parse HEAD)
entry() {   # entry <name> [yanked extra]
  local tree; tree=$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import pkg_index; print(pkg_index.tree_hash(sys.argv[2]))' "$root/scripts/lib" "$R/recipes/$1")
  printf '"%s":{"kind":"recipe","version":"%s","commit":"%s","tree":"%s","requires_core":">=1","path":"recipes/%s","yanked":%s,"core":false,"needs":[],"meta":{"title":"T"}}' \
    "$1" "${3:-1.0.0}" "$commit" "$tree" "$1" "${2:-false}"
}
live=$pk/index/official/live
publish() {
  local IFS=,; mkdir -p "$live"
  printf '{"format":1,"serial":3,"generated":"2026-12-01T00:00:00Z","expires":"2026-12-20T00:00:00Z","repo":"official","packages":{%s}}' "$*" > "$live/index.json"
  rm -f "$live/index.json.sig"; ssh-keygen -q -Y sign -f "$WORK/good" -n hobnix-index "$live/index.json" 2>/dev/null
}
answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1 rc=0; shift
  if [ -d "$pk/index-cache" ]; then chmod -R u+w "$pk/index-cache"; rm -rf "$pk/index-cache"; fi
  if [ "$tool" = bash ]; then bash "$root/scripts/pkg.sh" --show "$@" 2>/dev/null </dev/null || rc=$?
  else "$bin" pkg --show "$@" 2>/dev/null </dev/null || rc=$?; fi
  echo "rc=$rc"
}
same() { check_eq "$1" "$(answer bash "${@:2}")" "$(answer rust "${@:2}")"; }

echo "-- nothing fetched yet"
same "no index: refused" plain
publish "$(entry plain)" "$(entry full)" "$(entry cap)" "$(entry ext)" "$(entry slots)" "$(entry broken)" "$(entry odd)" "$(entry breaks)"
echo "-- the packages"
for n in plain full cap ext slots odd breaks; do same "$n" "$n"; check_eq "$n is shown" "status	ok" "$(answer rust "$n" | head -n 1)"; done
check_eq "a manifest that does not parse: refused in both (the parser words differ)" "$(answer bash broken | grep -v ^reason)" "$(answer rust broken | grep -v ^reason)"
check_eq "its status line" "status	refused" "$(answer rust broken 2>/dev/null | head -n 1)" 
same "no such package" nothing
same "another repository" plain --repo team
echo "-- what is on"
printf 'gone\n' > "$HS_STATE_DIR/capabilities-on"; printf 'backup\n' > "$HS_STATE_DIR/capabilities-off"
same "switched on and off at once" ext
printf '[package.demo]\nversion = "1.0.0"\n[package.off]\nversion = "1.0.0"\n' > "$pk/installed.toml"
same "applied recipes count" ext
printf 'games\tvpsHost\nntfy\tproxyStatusUrl\n' > "$WORK/core.tsv"; export HS_CAPABILITIES_TSV=$WORK/core.tsv HS_WEB_VPS_HOST=vps HS_WEB_PROXY_URL=false
same "the old web variables" ext
echo "-- the index refuses"
publish "$(entry plain true)"; same "withdrawn" plain
publish "$(entry plain false 1.0.1)"; same "a manifest that does not match the index" plain
echo "-- a repository of release tags"
T=$WORK/team-git; mkdir -p "$T/demo"
git -C "$T" init -q . && git -C "$T" config user.email t@t && git -C "$T" config user.name t && git -C "$T" config commit.gpgsign false
printf 'name = "demo"\nversion = "1.0.0"\nkind = "recipe"\n' > "$T/demo/package.toml"
printf '[package.demo]\nkind = "recipe"\nversion = "1.0.0"\npath = "demo"\n' > "$T/index.toml"
git -C "$T" add -A && git -C "$T" commit -q -m one
git -C "$T" -c gpg.format=ssh -c user.signingkey="$WORK/good" tag -s -m v1.0.0 v1.0.0
rm -rf "$pk/index"; cp -R "$T" "$pk/repos/team"; mkdir -p "$pk/keys"
printf '[[repo]]\nname = "team"\nurl = "/srv/team"\n' > "$pk/repos.toml"
signers "$pk/keys/team.signers" "$WORK/good" git
same "the tag and its commit" demo
finish

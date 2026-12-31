#!/usr/bin/env bash
# hs sys pkg fit: the Rust operation (hobnix_core::ops "pkg fit", `hobnix pkg --fit`) and `pkg-fit.sh` (bash) side by side, on the same signed
# index, a stand-in incus and a meminfo file. The contract is stdout and the exit code: both must be the same, byte for byte.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, off Linux or without jq the test is skipped (77).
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

have jq || { skip "needs jq"; finish; exit 0; }
export HS_CAPABILITIES_FILE=$WORK/etc-capabilities HS_ETC_DIR=$WORK/etc HS_PROC=$WORK/proc
: > "$HS_CAPABILITIES_FILE"; mkdir -p "$HS_STATE_DIR" "$WORK/bin" "$HS_PROC"
printf 'MemTotal: 16777216 kB\nMemFree: 1000 kB\nMemAvailable: 8388608 kB\n' > "$HS_PROC/meminfo"
fake_incus "$WORK/bin/incus" <<FAKE
case "\$*" in
  "query /1.0/profiles/default") cat "$WORK/profile" ;;
  "query /1.0/storage-pools?recursion=1") echo '[{"name":"other","driver":"dir","config":{}},{"name":"fastpool","driver":"zfs","config":{"source":"rpool/incus"}}]' ;;
  "query /1.0/storage-pools/fastpool/resources") echo '{"space":{"used":107374182400,"total":214748364800}}' ;;
  "query /1.0/storage-pools/other/resources") echo '{"space":{"used":0,"total":999999999999999}}' ;;
  "query /1.0/resources") cat "$WORK/resources" ;;
  "list -f csv -c n") cat "$WORK/names" ;;
  "list -f json") cat "$WORK/instances" ;;
  *) exit 1 ;;
esac
FAKE
export PATH=$WORK/bin:$PATH HS_INCUS=$WORK/bin/incus
echo '{"devices":{"eth0":{"type":"nic"},"root":{"type":"disk","path":"/","pool":"fastpool"}}}' > "$WORK/profile"
echo '{"gpu":{"cards":[],"total":0}}' > "$WORK/resources"
echo web > "$WORK/names"; echo '[{"name":"web","status":"Running","type":"container","expanded_devices":{},"expanded_config":{}}]' > "$WORK/instances"

R=$pk/repos/official; mkdir -p "$R/recipes"
git -C "$R" init -q . && git -C "$R" config user.email t@t && git -C "$R" config user.name t && git -C "$R" config commit.gpgsign false
pkgdir() {   # pkgdir <name> <more package.toml, %b>
  mkdir -p "$R/recipes/$1"; printf 'name = "%s"\nversion = "1.0.0"\nkind = "recipe"\n%b' "$1" "$2" > "$R/recipes/$1/package.toml"
}
uses() { printf '[app.uses]\\nram_mb = %s\\ndisk_gb = %s\\n' "$1" "$2"; }
pkgdir small "$(uses 1024 10)"; pkgdir hungry "$(uses 12000 10)"; pkgdir huge "$(uses 32768 10)"; pkgdir bigdisk "$(uses 1024 500)"
pkgdir silent 'needs = ["docker"]\n'; pkgdir half "needs = [\"share\"]\n$(uses 512 0)"; pkgdir gpuapp "uses = [\"gpu\"]\n$(uses 512 1)"
pkgdir needsy "needs = [\"docker\", \"share\", \"tailscale\"]\n$(uses 512 1)"; pkgdir odd "needs = [\"quantum\"]\n$(uses 512 1)"
pkgdir bad "$(uses '"x"' 99999999)"; pkgdir later "$(uses 512 1)"; pkgdir there "$(uses 512 1)"
git -C "$R" add -A && git -C "$R" commit -q -m one
commit=$(git -C "$R" rev-parse HEAD)
entry() {   # entry <name> [requires_core]
  local tree; tree=$(python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import pkg_index; print(pkg_index.tree_hash(sys.argv[2]))' "$root/scripts/lib" "$R/recipes/$1")
  printf '"%s":{"kind":"recipe","version":"1.0.0","commit":"%s","tree":"%s","requires_core":"%s","path":"recipes/%s","yanked":false,"core":false,"needs":[],"meta":{"title":"T"}}' \
    "$1" "$commit" "$tree" "${2:->=1}" "$1"
}
live=$pk/index/official/live
publish() {
  local IFS=,; mkdir -p "$live"
  printf '{"format":1,"serial":3,"generated":"2026-12-01T00:00:00Z","expires":"2026-12-20T00:00:00Z","repo":"official","packages":{%s}}' "$*" > "$live/index.json"
  rm -f "$live/index.json.sig"; ssh-keygen -q -Y sign -f "$WORK/good" -n hobnix-index "$live/index.json" 2>/dev/null
}
answer() {   # answer <tool>: stdout, then the exit code
  local rc=0
  if [ -d "$pk/index-cache" ]; then chmod -R u+w "$pk/index-cache"; rm -rf "$pk/index-cache"; fi
  if [ "$1" = bash ]; then bash "$root/scripts/pkg-fit.sh" 2>/dev/null </dev/null || rc=$?
  else "$bin" pkg --fit 2>/dev/null </dev/null || rc=$?; fi
  echo "rc=$rc"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust)"; }

echo "-- nothing fetched yet"
same "no index: no line"
publish "$(entry small)" "$(entry hungry)" "$(entry huge)" "$(entry bigdisk)" "$(entry silent)" "$(entry half)" "$(entry gpuapp)" \
  "$(entry needsy)" "$(entry odd)" "$(entry bad)" "$(entry later '>=999')" "$(entry there)"
mkdir -p "$pk/current/there"; cp "$R/recipes/there/package.toml" "$pk/current/there/"
printf '[package.there]\nversion = "1.0.0"\nrepo = "official"\n' > "$pk/installed.toml"
echo "-- the comparison"
same "no card, no docker, tailscale off"
check_eq "there are lines" yes "$([ "$(answer rust | wc -l)" -gt 20 ] && echo yes || echo no)"
echo '{"gpu":{"cards":[{"driver":"nvidia"}],"total":1}}' > "$WORK/resources"
echo docker > "$WORK/names"; echo '[{"name":"docker","status":"Running","type":"container","expanded_devices":{},"expanded_config":{}}]' > "$WORK/instances"; echo tailscale > "$HS_CAPABILITIES_FILE"
same "an NVIDIA card, docker and tailscale there"
echo '{"gpu":{"cards":[{"driver":"i915"}],"total":1}}' > "$WORK/resources"; same "another card"
echo '{}' > "$WORK/resources"; echo '{"devices":{}}' > "$WORK/profile"; rm "$HS_PROC/meminfo"
same "no card facts, no root pool, no meminfo"
rm "$WORK/resources" "$WORK/profile" "$WORK/names" "$WORK/instances"
same "incus does not answer"
finish

#!/usr/bin/env bash
# hs sys pkg states: the Rust operation (hobnix_core::ops "pkg states", `hobnix pkg --states`) and `pkg.sh --states` (python merge of the five inputs) side by
# side, on the same signed index (made here with a throwaway key), copies in current/, parts, recipe folders and a fake incus. The contract of the row is
# stdout and the exit code: both must be the same, byte for byte.
# Not compared: the text on stderr; `--kind` and `--health` of the script (apps-list.sh uses them; the program serves only the row of `hs sys pkg states`).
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
unset HOBNIX_LOG HS_CALLER HS_UNIT HS_NIXOS_DIR HS_REGISTRY HS_SETTINGS_DIR HS_CAPABILITIES_TSV_OVERLAY HS_DC HS_MACHINE_FILE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts HS_SETTINGS_DIR=$WORK/state/settings
pk=$HS_STATE_DIR/packages
mkdir -p "$pk" "$HS_PACKAGES_ROOT/config/trusted-keys" "$HS_SETTINGS_DIR" "$WORK/bin" "$WORK/recipes" "$WORK/etc" "$WORK/parts" "$WORK/state/generated"
ssh-keygen -q -t ed25519 -N '' -f "$WORK/good" -C ci >/dev/null
ssh-keygen -q -t ed25519 -N '' -f "$WORK/evil" -C ci >/dev/null
signers() {   # signers <file> <key> <namespaces>
  printf 'ci@test namespaces="%s" %s\n' "$3" "$(cut -d' ' -f1,2 "$2.pub")" > "$1"
}
signers "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers" "$WORK/good" hobnix-index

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
cur=$pk/current
inst() {   # inst <name> [version] [repo]
  printf '[package.%s]\n' "$1"; [ -z "${2:-}" ] || printf 'version = "%s"\n' "$2"; [ -z "${3:-}" ] || printf 'repo = "%s"\n' "$3"; echo
}
level() {   # level <version> <requires_core> [extra json] [yanked] [title]
  printf '{"kind":"recipe","version":"%s","commit":"%s","tree":"%s","requires_core":"%s","path":"recipes/x","yanked":%s,"core":false,"needs":[],"audience":"generic","meta":{"title":"%s"}%s}' \
    "$1" "$commit" "$tree" "$2" "${4:-false}" "${5-T}" "${3:-}"
}
copy() {   # copy <name> [package.toml text]
  mkdir -p "$cur/$1"; printf '%b' "${2:-name = \"$1\"\nversion = \"1.0.0\"\nkind = \"recipe\"\n}" > "$cur/$1/package.toml"
}

answer() {   # answer <tool>: stdout, then the exit code
  if [ "$1" = bash ]; then bash "$root/scripts/pkg.sh" --states 2>/dev/null </dev/null; else "$bin" pkg --states 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust)"; }
export HS_RECIPES_DIR=$WORK/recipes HS_ETC_DIR=$WORK/etc HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=$WORK/core.tsv HS_PACKAGES_DIR=$WORK/parts
export HS_MACHINE_FILE=$WORK/machine.toml HS_INCUS=$WORK/bin/incus
: > "$HS_CAPABILITIES_TSV"; : > "$WORK/machine.toml"
# the fake: `incus list -f csv -c ns` and the json list answer from one file of "name,STATE" lines; "fail" in it is an incus that does not answer
cat > "$WORK/bin/incus" <<FAKE
#!/bin/sh
names="$WORK/instances"
if grep -qx fail "\$names"; then echo "incus: cannot connect" >&2; exit 1; fi
case "\$*" in
  "list -f csv -c ns") cat "\$names" ;;
  "list -f csv -c n"|"list -c n -f csv") cut -d, -f1 "\$names" ;;
  "list -f json") printf '['; sep=; while IFS=, read -r n s; do printf '%s{"name":"%s","type":"container","status":"%s","expanded_devices":{}}' "\$sep" "\$n" "\$s"; sep=,; done < "\$names"; printf ']\n' ;;
  *) exit 3 ;;
esac
FAKE
chmod +x "$WORK/bin/incus"; export PATH=$WORK/bin:$PATH
instances() { printf '%s\n' "$@" > "$WORK/instances"; [ "$#" -gt 0 ] || : > "$WORK/instances"; }
recipe() {   # recipe <name> <run.sh text>
  mkdir -p "$HS_RECIPES_DIR/$1"; printf '%b' "$2" > "$HS_RECIPES_DIR/$1/run.sh"
}
part() {   # part <name> <capability.toml text>
  mkdir -p "$HS_PACKAGES_DIR/$1"; printf '%b' "$2" > "$HS_PACKAGES_DIR/$1/capability.toml"
}

echo "-- nothing is known"
instances
same "no index, no recipe, no part, no instance"

echo "-- recipes, parts and the market together"
publish official "$live" "$WORK/good" \
  "arr:$(level 1.2.0 '>=1')" "zoraxy:$(level 1.0.0 '>=1')" "ntfy:$(level 2.0.0 '>=99')" "gamehub:$(level 1.0.0 '>=1')" "idle:$(level 1.0.0 '>=1')"
{ inst arr 1.0.0 official; inst zoraxy 1.0.0 official; inst gamehub 1.0.0 official; inst gone 1.0.0 official; } > "$pk/installed.toml"
for n in arr zoraxy gamehub gone; do copy "$n"; done
recipe arr '# recipe: arr: movies and shows\nct=${RECIPE_NAME:-radarr}\n'
recipe zoraxy '# recipe: zoraxy: reverse proxy\nct=${RECIPE_NAME:-zoraxy}\n'
recipe local '# recipe: a recipe only in the tree\nct=${RECIPE_NAME:-localct}\n'
part metrics 'name = "metrics"\ntitle = "Metrics (Prometheus)"\n'
part games 'name = "games"\ntitle = "Game PCs"\nextension = true\n'
instances 'radarr,RUNNING' 'zoraxy,STOPPED' 'localct,RUNNING'
same "an app that runs, one that is stopped, a tree recipe, a part, an extension, a package with a copy, an orphan"
instances 'radarr,RUNNING'
same "an instance that is not there any more"
printf 'metrics\n' > "$WORK/caps"
same "a part that is on"
printf 'metrics\ngames\n' > "$HS_STATE_DIR/generated/capabilities" 2>/dev/null || true
instances fail
same "incus does not answer: the stage comes from the recipe list"
instances 'radarr,RUNNING'
echo "-- a repository that does not verify"
sign "$live/index.json" "$WORK/evil"
same "an index signed by a key that is not trusted: the market is empty, the rest is still there"
sign "$live/index.json" "$WORK/good"
finish

#!/usr/bin/env bash
# hs sys recipes list: the Rust operation (rust:recipes, hobnix_core::ops "recipes list") and recipes-list.sh side by side, on the same
# recipe folders, state folder and fake incus. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the row does not promise it:
#   - the order of the names in another locale (both run with LC_ALL=C; a hardware step compares them on a server);
#   - a description whose first letter is not ASCII (bash ${d^} follows the locale, the program raises ASCII letters only);
#   - words after --list: the script ignores them, the program refuses them (exit 1);
#   - a run.sh that is not UTF-8: the program reads it with replacement characters.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_DC HS_MACHINE_FILE HS_REGISTRY
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_RECIPES_DIR=$WORK/recipes HS_STATE_DIR=$WORK/state
mkdir -p "$HS_RECIPES_DIR" "$HS_STATE_DIR" "$WORK/bin"

# the fake answers both forms of the list from one file of names; "fail" in it is an incus that does not answer
fake_incus "$WORK/bin/incus" <<FAKE
names="$WORK/instances"
if grep -qx fail "\$names"; then echo "incus: cannot connect" >&2; exit 1; fi
case "\$*" in
  "list -f csv -c n"|"list -c n -f csv") cat "\$names" ;;
  "list -f json") printf '['; sep=; while read -r n; do printf '%s{"name":"%s","type":"container","status":"Running","expanded_devices":{}}' "\$sep" "\$n"; sep=,; done < "\$names"; printf ']\n' ;;
  *) exit 3 ;;
esac
FAKE
export PATH=$WORK/bin:$PATH
export HS_MACHINE_FILE=$WORK/machine.toml
: > "$WORK/machine.toml"

recipe() {   # recipe <name> <run.sh text, printf %b> [package.toml]
  mkdir -p "$HS_RECIPES_DIR/$1"; printf '%b' "$2" > "$HS_RECIPES_DIR/$1/run.sh"
}
instances() { printf '%s\n' "$@" > "$WORK/instances"; [ "$#" -gt 0 ] || : > "$WORK/instances"; }
same() {   # same <what>
  local a b
  a=$(bash "$root/scripts/recipes-list.sh" --list 2>/dev/null </dev/null; echo "rc=$?")
  b=$("$bin" recipes --list 2>/dev/null </dev/null; echo "rc=$?")
  check_eq "$1" "$a" "$b"
  [ "$a" = "$b" ] || { printf '%s\n--\n%s\n' "$a" "$b" | head -20; }
}

echo "-- descriptions"
recipe arr '# recipe: arr: radarr and friends\nct=${RECIPE_NAME:-radarr}\n'
recipe plain 'echo hi\n'
recipe crlf '# recipe: crlf: windows line\r\nct=${RECIPE_NAME:-crlf}\r\n'
recipe upper '# recipe: UPPER: mixed Case\nct=${RECIPE_NAME:-upper}\n'
recipe other '# recipe: lower start\napp=${RECIPE_NAME:-other-ct}; ct=$app\n'
recipe twice '# recipe: first\n# recipe: second\nct=${RECIPE_NAME:-a.b_c-d}\nct=${RECIPE_NAME:-later}\n'
recipe empty-name 'ct=${RECIPE_NAME:-}\n'
recipe no-brace 'ct=${RECIPE_NAME:-abc\n'
recipe indented '  ct=${RECIPE_NAME:-abc}\n'
instances radarr
same "descriptions and instance names"

echo "-- states"
instances radarr crlf other-ct
same "some there"
instances
same "none there"
recipe pelican '# recipe: pelican: panel\n'
recipe matrix-hook '# recipe: hook\n'
recipe sunshine '# recipe: sunshine: parked\nct=${RECIPE_NAME:-sunshine}\n'
instances pelican-panel
same "partly"
instances pelican-panel pelican-wings synapse
same "pelican both, matrix-hook without its file"
: > "$HS_STATE_DIR/matrix-hook"
same "matrix-hook with its file"
printf 'A=1\nRUNS=docker\n' > "$HS_STATE_DIR/recipe-radarr.conf"
printf 'RUNS=docker\r\nRUNS=host\n' > "$HS_STATE_DIR/recipe-other-ct.conf"
instances radarr docker
same "an app that runs in docker"
instances fail
same "incus does not answer"

echo "-- the domain controller"
recipe domain '# recipe: domain: controller\nct=$(dc_name)\n'
instances dc2 dc10 radarr
same "dc2"
instances dc10 dc3
same "first dc<number>"
instances radarr
same "no dc"
printf 'dcName = "ad1"\n' > "$WORK/machine.toml"
instances ad1
same "dcName of machine.toml"
echo "-- names that do not count, a folder without run.sh"
recipe BadName 'x\n'; recipe -dash 'x\n'
mkdir -p "$HS_RECIPES_DIR/no-script"
same "plain folder"

check_eq "words after --list are refused" 1 "$("$bin" recipes --list x >/dev/null 2>&1; echo $?)"
finish

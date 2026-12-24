#!/usr/bin/env bash
# hs sys ct profiles: the Rust operation (rust:ct --profiles, hobnix_core::ops "instance profiles") and `manage-ct.sh --profiles` side by side,
# with the same answers of a fake incus. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared: the text on stderr; an Incus that does not answer (the program ends with an error, the row then runs the script).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, off Linux or without jq the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v jq >/dev/null 2>&1 || { echo "  skip  needs jq"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_REGISTRY
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
mkdir -p "$WORK/bin"
# the one answer, for the client's list and for the API path alike
fake_incus "$WORK/bin/incus" <<FAKE
case "\$*" in
  "profile list -f json"|"query /1.0/profiles?recursion=1") [ -f "$WORK/profiles.json" ] || exit 1; cat "$WORK/profiles.json" ;;
  *) exit 3 ;;
esac
FAKE
export PATH=$WORK/bin:$PATH
same() {   # same <what>
  local a b
  a=$(bash "$root/scripts/manage-ct.sh" --profiles 2>/dev/null </dev/null; echo "rc=$?")
  b=$("$bin" ct --profiles 2>/dev/null </dev/null; echo "rc=$?")
  check_eq "$1" "$a" "$b"
  [ "$a" = "$b" ] || { printf '%s\n--\n%s\n' "$a" "$b" | head -20; }
}

echo "-- lists"
echo '[]' > "$WORK/profiles.json"
same "no profile"
cat > "$WORK/profiles.json" <<'JSON'
[{"name":"default","description":"Default Incus profile","devices":{"root":{"type":"disk","path":"/","pool":"default"},"eth0":{"type":"nic","network":"incusbr0","name":"eth0"}}},
 {"name":"vlan20","description":"IoT\tnetwork\nwith lines","devices":{"eth0":{"type":"nic","nictype":"bridged","parent":"br20"}}},
 {"name":"both","description":"","devices":{"a":{"type":"nic","network":"n1","parent":"p1"},"b":{"type":"nic","network":"n2"}}},
 {"name":"nodesc","devices":{"eth0":{"type":"nic","parent":"br0"}}},
 {"name":"nonet","description":"disk only","devices":{"root":{"type":"disk","path":"/","pool":"default"}}},
 {"name":"nodevices","description":"x"},
 {"name":"bare","description":"a\\b","devices":{"eth0":{"type":"nic"}}}]
JSON
same "profiles with and without a card, description, parent and network"

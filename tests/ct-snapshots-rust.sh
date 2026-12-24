#!/usr/bin/env bash
# hs sys ct snapshots <ct>: the Rust operation (rust:ct <ct> --snapshots, hobnix_core::ops "instance snapshots") and `manage-ct.sh <ct> --snapshots`
# side by side, with the same answers of a fake incus. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared: the text on stderr; a name that is no instance name but one Incus knows (remote:name): the program refuses it before it asks;
# an Incus that does not answer (the program ends with an error, the row then runs the script).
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
mkdir -p "$WORK/bin" "$WORK/snaps"
# an instance exists when snaps/<name>.json does
fake_incus "$WORK/bin/incus" <<FAKE
case "\$1" in
  info) [ -f "$WORK/snaps/\$2.json" ] ;;
  query)
    case "\$2" in
      /1.0/instances/*/snapshots\?recursion=1) n=\${2#/1.0/instances/}; n=\${n%/snapshots*}; [ -f "$WORK/snaps/\$n.json" ] && cat "$WORK/snaps/\$n.json" || exit 1 ;;
      /1.0/instances/*) printf '{"type":"container"}\n' ;;
      *) exit 3 ;;
    esac ;;
  *) exit 3 ;;
esac
FAKE
export PATH=$WORK/bin:$PATH
same() {   # same <what> <instance>
  local a b
  a=$(bash "$root/scripts/manage-ct.sh" "$2" --snapshots 2>/dev/null </dev/null; echo "rc=$?")
  b=$("$bin" ct "$2" --snapshots 2>/dev/null </dev/null; echo "rc=$?")
  check_eq "$1" "$a" "$b"
  [ "$a" = "$b" ] || { printf '%s\n--\n%s\n' "$a" "$b" | head -20; }
}

echo "-- snapshots"
echo '[]' > "$WORK/snaps/none.json"
cat > "$WORK/snaps/web.json" <<'JSON'
[{"name":"web/manual-20261201-1000","created_at":"2026-12-01T10:00:12.345678901+01:00"},
 {"name":"auto-1","created_at":"2026-12-02T03:15:00Z"},
 {"name":"odd\tname","created_at":"short"}]
JSON
same "an instance without snapshots" none
same "snapshots: short name, minute" web
echo "-- no such instance"
same "an instance that does not exist" ghost
same "not a name" 'Bad Name'
same "a path in the name" '../x'

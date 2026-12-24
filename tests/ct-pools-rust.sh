#!/usr/bin/env bash
# hs sys ct pools: the Rust operation (rust:ct, hobnix_core::ops "instance pools") and ct-pools.sh side by side, with the same answers of a fake
# incus and the same machine.toml. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the row does not promise it:
#   - a server without jq (the script prints nothing, the program does not need it);
#   - the knobs HS_MNT_BULK and HS_DISKS_ROOT: the script moves the bulk folders with them, the program uses /bulk, /mnt/bulk and
#     /var/lib/hs/disks (the script runs here with the same values as defaults);
#   - space that is no whole number (Incus does not write one);
#   - a pool without a name (Incus has none): `read` of the script skips the empty field and shifts the rest, the program skips the pool.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_REGISTRY HS_INCUS HS_MNT_BULK HS_DISKS_ROOT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_MACHINE_FILE=$WORK/machine.toml
mkdir -p "$WORK/bin"

# the answers come from files: the list, and for each pool `res-<name>` (missing = the question fails)
fake_incus "$WORK/bin/incus" <<FAKE
case "\$1 \$2" in
  "query /1.0/storage-pools?recursion=1") [ -f "$WORK/list.json" ] || exit 1; cat "$WORK/list.json" ;;
  "query /1.0/storage-pools/"*"/resources")
    n=\${2#/1.0/storage-pools/}; n=\${n%/resources}
    [ -f "$WORK/res-\$n" ] || exit 1; cat "$WORK/res-\$n" ;;
  *) exit 3 ;;
esac
FAKE
export PATH=$WORK/bin:$PATH

same() {   # same <what>
  local a b
  a=$(HS_INCUS=$WORK/bin/incus bash "$root/scripts/ct-pools.sh" 2>/dev/null </dev/null; echo "rc=$?")
  b=$("$bin" ct --pools 2>/dev/null </dev/null; echo "rc=$?")
  check_eq "$1" "$a" "$b"
  [ "$a" = "$b" ] || { printf '%s\n--\n%s\n' "$a" "$b" | head -20; }
}
resources() { printf '{"space":{"used":%s,"total":%s}}\n' "$2" "$3" > "$WORK/res-$1"; }

echo "-- no list"
same "incus does not answer"
echo '[]' > "$WORK/list.json"
same "no pool"

echo "-- kinds"
cat > "$WORK/machine.toml" <<'TOML'
pools = { tank = { role = "data", kind = "zfs" }, fast = { role = "apps", kind = "zfs" }, fast2 = { role = "apps", kind = "zfs" } }
TOML
cat > "$WORK/list.json" <<'JSON'
[{"name":"default","driver":"zfs","config":{"source":"fast/incus"}},
 {"name":"dirdefault","driver":"dir","config":{"source":"/var/lib/incus/storage-pools/default"}},
 {"name":"bulk1","driver":"dir","config":{"source":"/bulk/data-01/incus"}},
 {"name":"mnt","driver":"dir","config":{"source":"/mnt/bulk/x"}},
 {"name":"disks","driver":"dir","config":{"source":"/var/lib/hs/disks/y"}},
 {"name":"exactroot","driver":"dir","config":{"source":"/bulk"}},
 {"name":"slash","driver":"dir","config":{"source":"/bulk/"}},
 {"name":"made","driver":"zfs","config":{"source":"fast2/incus"}},
 {"name":"datapool","driver":"zfs","config":{"source":"tank/incus"}},
 {"name":"nosource","driver":"dir","config":{}},
 {"name":"emptysource","driver":"dir","config":{"source":""}},
 {"name":"noconfig","driver":"btrfs"},
 {"name":"default-dir","driver":"dir","config":{"source":"fast/x"}}]
JSON
for p in default dirdefault bulk1 mnt disks exactroot slash made datapool; do resources "$p" 10 100; done
same "what makes a pool fast, bulk or other"
echo "-- space"
resources default 40 100
resources bulk1 0 0
printf '{"space":{"total":100}}\n' > "$WORK/res-mnt"
printf '{"space":{"used":5}}\n' > "$WORK/res-disks"
printf '{}\n' > "$WORK/res-made"
printf 'not json\n' > "$WORK/res-datapool"
rm -f "$WORK/res-dirdefault" "$WORK/res-slash"
same "space that is missing or does not read"
printf '{"space":{"used":9223372036854775807,"total":9223372036854775807}}\n' > "$WORK/res-default"
same "large numbers"
echo "-- no pools table: the legacy layout"
: > "$WORK/machine.toml"
same "legacy layout"
finish

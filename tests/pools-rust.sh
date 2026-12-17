#!/usr/bin/env bash
# The pools of this server: `hobnix pools rows` and `hobnix pools snap-root` (hobnix_core::pools) and the shell functions `pools_rows` of scripts/lib/pools.sh
# and `snap_root` of scripts/lib/bulkpath.sh side by side, over the same machine.toml, old bulk-type file and settings. Both must print the same bytes.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a machine.toml that Python's tomllib and the Rust parser read differently (TOML 1.0 against 1.1);
#   - a pool name with a tab, a line break or a character that is no UTF-8 (the table would not be one line a pool);
#   - HS_MACHINE_CACHE (only the long-running services have it; the program always reads the file).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, off Linux or without python3 the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_MACHINE_FILE=$WORK/machine.toml HS_BULK_TYPE_FILE=$WORK/bulk-type

shell_side() {   # prints pools_rows, a line with a dash, snap_root
  # shellcheck source=scripts/lib/bulkpath.sh
  ( . "$SCRIPTS/lib/bulkpath.sh"; pools_rows; echo "--"; snap_root )
}
rust_side() { { "$bin" pools rows; echo "--"; "$bin" pools snap-root; } 2>"$WORK/rs.err"; }
compare() {   # compare <what> <number of pool rows>
  shell_side > "$WORK/sh.out" 2>/dev/null
  rust_side > "$WORK/rs.out"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 600) | rs $(cat -A "$WORK/rs.out" | head -c 600) $(head -c 200 "$WORK/rs.err")"; fi
  check_eq "$1: pools" "$2" "$(sed '/^--$/,$d' "$WORK/sh.out" | wc -l | tr -d ' ')"
}
toml() { printf '%b' "$1" > "$HS_MACHINE_FILE"; }
reset() { rm -f "$HS_MACHINE_FILE" "$HS_BULK_TYPE_FILE"; unset HS_BULK HS_POOLS_ROOT; }

echo "-- the table pools"
reset
toml '[pools.tank]\nrole = "data"\nkind = "zfs"\n[pools.fast]\nrole = "apps"\nkind = "zfs"\n'
compare "two zfs pools" 2
toml 'pools = { store = { role = "data", kind = "snapraid" }, fast = { role = "apps", kind = "zfs" } }\n'
compare "an inline table with a SnapRAID pool" 2
export HS_POOLS_ROOT=/mnt/pools
compare "the SnapRAID folder under HS_POOLS_ROOT" 2
export HS_BULK=/srv/bulk
compare "HS_BULK wins" 2
unset HS_BULK HS_POOLS_ROOT
toml '[pools.b]\nrole = "data"\nkind = "snapraid"\n[pools.a]\nrole = "data"\nkind = "snapraid"\n'
compare "two SnapRAID pools: the first by name" 2
toml '[pools.ok]\nrole = "data"\nkind = "zfs"\n[pools.badrole]\nrole = "other"\nkind = "zfs"\n[pools.badkind]\nrole = "data"\nkind = "ext4"\n[pools.norole]\nkind = "zfs"\n[pools.nokind]\nrole = "data"\n[pools.number]\nrole = 1\nkind = "zfs"\n'
compare "entries that are not pools are skipped" 1
toml 'pools = {}\nbulkType = "snapraid"\n'
compare "an empty table is no pool and never the legacy layout" 0
toml 'pools = 5\n'
compare "a number is no pool either" 0
toml 'pools = "x"\n'
compare "nor is a text" 0
toml 'pools = ["a", "b"]\n'
compare "nor is a list" 0
toml '[pools]\nlonely = "text"\n'
compare "an entry that is no table" 0
toml '[pools.Zed]\nrole = "data"\nkind = "zfs"\n[pools.alpha]\nrole = "data"\nkind = "zfs"\n[pools.beta2]\nrole = "apps"\nkind = "zfs"\n'
compare "names in the order of the code points, not the locale" 3
toml '[pools.tank]\r\nrole = "data"\r\nkind = "zfs"\r\n'
compare "a file saved on Windows" 1

echo "-- the legacy layout"
reset
compare "no machine.toml" 2
toml 'language = "de"\n'
compare "a machine.toml without pools or bulkType" 2
toml 'bulkType = "snapraid"\n'
compare "bulkType snapraid" 2
toml 'bulkType = "zfs"\n'
compare "bulkType zfs" 2
toml 'bulkType = "ext4"\n'
compare "a kind that does not exist is zfs" 2
toml 'bulkType = ["snapraid", "zfs"]\n'
compare "a list: its first item" 2
toml 'bulkType = [5]\n'
compare "a list of numbers" 2
toml 'bulkType = true\n'
compare "a boolean" 2
toml 'bulkType = 7\n'
compare "a number" 2
toml 'bulkType = ""\n'
compare "an empty text" 2
toml 'bulkType = = =\n'
compare "a file that does not parse" 2
echo snapraid > "$HS_BULK_TYPE_FILE"
compare "the old file when machine.toml says nothing: snapraid" 2
toml 'bulkType = "zfs"\n'
compare "bulkType beats the old file" 2
toml 'bulkType = ""\n'
compare "an empty bulkType falls back to the old file" 2
printf 'snapraid\nzfs\n' > "$HS_BULK_TYPE_FILE"; rm -f "$HS_MACHINE_FILE"
compare "the first line of the old file" 2
printf 'other\n' > "$HS_BULK_TYPE_FILE"
compare "an old file with another word" 2
printf 'snapraid' > "$HS_BULK_TYPE_FILE"
compare "an old file without a newline" 2
: > "$HS_BULK_TYPE_FILE"
compare "an empty old file" 2
printf 'snapraid\n' > "$HS_BULK_TYPE_FILE"; export HS_POOLS_ROOT=/mnt/p
compare "the legacy bulk pool is a SnapRAID pool under HS_POOLS_ROOT" 2
HS_POOLS_ROOT=
compare "an empty HS_POOLS_ROOT" 2
finish

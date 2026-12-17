#!/usr/bin/env bash
# The storage checks of the health check that Rust has taken over (ZFS pools, the SnapRAID layout and its scrub, free space; hobnix_core::health,
# `hobnix health problems`) and scripts/health-check.sh --list side by side, over the same fake zpool, systemctl, df and mountpoint on the PATH, the same
# fake manage-pool.sh, machine.toml and pretended time (HS_NOW). The script also runs the areas that are not ported; the test compares only the lines of
# the keys of the areas under test. The contract is the key and the text of each problem, in the same order, byte for byte.
# A root test: the script looks at fixed paths (/var/lib/snapraid, /mnt/bulk/cache) that the test has to create; it does so only where they are not
# there yet, and removes them again. `date` and `find` are the real ones.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a pool name that is a pattern of grep (the script takes it as one, the program as a text);
#   - a server without zpool (the test always has the fake first on the PATH);
#   - a manage-pool.sh that runs longer than the limit;
#   - text that is not UTF-8.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77).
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
need_root
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/none HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_ACK_FILE=$WORK/ack HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks
NOW=$HS_NOW; DAY=86400
ZP=$WORK/zp; DF=$WORK/df; MOUNTED=$WORK/mounted
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/bin" "$ZP" "$DF" "$WORK/temp"
AREAS='^(zfs|bulk|space):'
# `space:cache-backlog` is a problem of the capacity area (scripts/lib/capacity.sh), which is not ported yet
NOT_HERE='^space:cache-backlog'

# the scripts folder with a fake manage-pool.sh: the health check runs bulk --members of the folder it is in
cp -r "$SCRIPTS" "$WORK/scripts"
printf '#!/usr/bin/env bash\n[ "$1 $2" = "bulk --members" ] && cat "%s/members" 2>/dev/null\nexit 0\n' "$WORK" > "$WORK/scripts/manage-pool.sh"
export HS_SCRIPTS=$WORK/scripts
# fakes: zpool and systemctl answer from files in $ZP, df from $DF/<path with slashes as underscores>, mountpoint says yes for the paths in $MOUNTED
cat > "$WORK/bin/zpool" <<FAKE
#!/usr/bin/env bash
z="$ZP"
case "\$*" in
  "list -H -o name") [ ! -e "\$z/names.fail" ] || exit 1; cat "\$z/names" 2>/dev/null ;;
  "status -x "*) cat "\$z/statusx-\$3" 2>/dev/null ;;
  "list -H -o health "*) cat "\$z/health-\$5" 2>/dev/null || exit 1 ;;
  "status "*) cat "\$z/status-\$2" 2>/dev/null ;;
  "get -Hp -o value creation "*) cat "\$z/creation-\$6" 2>/dev/null ;;
  "list -H -o name,cap") cat "\$z/cap" 2>/dev/null ;;
esac
exit 0
FAKE
cat > "$WORK/bin/systemctl" <<FAKE
#!/usr/bin/env bash
case "\$1" in list-unit-files) cat "$ZP/unitfiles" 2>/dev/null ;; esac
exit 0
FAKE
cat > "$WORK/bin/df" <<FAKE
#!/usr/bin/env bash
f="$DF/\$(printf '%s' "\$2" | tr '/' '_')"
[ -f "\$f" ] || exit 1
printf 'Use%%\n%s%%\n' "\$(cat "\$f")"
FAKE
cat > "$WORK/bin/mountpoint" <<FAKE
#!/usr/bin/env bash
[ -f "$MOUNTED" ] && grep -qxF -- "\$2" "$MOUNTED"
FAKE
chmod +x "$WORK/bin/zpool" "$WORK/bin/systemctl" "$WORK/bin/df" "$WORK/bin/mountpoint" "$WORK/scripts/manage-pool.sh"
export PATH=$WORK/bin:$PATH

reset() { rm -rf "${ZP:?}"/* "${DF:?}"/*; rm -f "$MOUNTED" "$WORK/members" "$HS_SCRUB_STATE" "$HS_MACHINE_FILE" "$HS_BULK_TYPE_FILE"; unset HS_BULK; }
compare() {   # compare <what> <number of problems>
  bash "$WORK/scripts/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" | grep -avE "$NOT_HERE" > "$WORK/sh.out" || true
  "$bin" health problems </dev/null 2>"$WORK/rs.err" | grep -aE "$AREAS" | grep -avE "$NOT_HERE" > "$WORK/rs.out" || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 900) | rs $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}
when() { date -u -d "@$1" '+%a %b %e %H:%M:%S %Y'; }   # a time as zpool prints it
pool() {   # pool <name> <status -x text> <scan line>: an imported pool
  printf '%s\n' "$1" >> "$ZP/names"
  printf '%s\n' "$2" > "$ZP/statusx-$1"
  printf '  pool: %s\n state: ONLINE\n  scan: %s\nconfig:\n' "$1" "$3" > "$ZP/status-$1"
}
set_df() { printf '%s' "$2" > "$DF/$(printf '%s' "$1" | tr '/' '_')"; }

echo "-- ZFS pools"
reset
compare "no pool, nothing to say" 0
rm -f "$ZP/names"
pool tank "pool 'tank' is healthy" "scrub repaired 0B in 00:10:02 with 0 errors on $(when "$((NOW - 3 * DAY))")"
pool fast "pool 'fast' is healthy" "scrub repaired 0B in 00:01:00 with 0 errors on $(when "$((NOW - 21 * DAY))")"
compare "healthy pools with a recent scrub" 0
pool bad "pool 'bad' is DEGRADED" "scrub in progress since $(when "$((NOW - 100))")"
printf 'DEGRADED\n' > "$ZP/health-bad"
compare "a pool that is not healthy, with its state" 1
pool worse "pool 'worse' has problems" "scrub in progress since $(when "$((NOW - 100))")"
compare "a pool whose state cannot be read is unknown" 2
reset
pool tank "pool 'tank' is healthy" "scrub repaired 0B in 00:10:02 with 0 errors on $(when "$((NOW - 21 * DAY - 1))")"
compare "a scrub a second past 21 days" 1
reset
pool tank "pool 'tank' is healthy" "scrub repaired 0B in 00:10:02 with 7 errors on $(when "$((NOW - DAY))")"
compare "a scrub with errors" 1
reset
pool tank "pool 'tank' is healthy" "scrub repaired 0B in 00:10:02 with 007 errors on $(when "$((NOW - 30 * DAY))")"
compare "007 errors counts as 7, and the scrub is old too" 2
reset
pool tank "pool 'tank' is healthy" "scrub repaired 0B in 00:10:02 with 0 errors on not a date at all"
compare "a date that date cannot read" 0
reset
pool tank "pool 'tank' is healthy" "none requested"
printf '%s\n' "$((NOW - 22 * DAY))" > "$ZP/creation-tank"
compare "never scrubbed, created 22 days ago" 1
printf '%s\n' "$((NOW - 21 * DAY))" > "$ZP/creation-tank"
compare "never scrubbed, created exactly 21 days ago" 0
printf 'x\n' > "$ZP/creation-tank"
compare "a creation time that is no number" 0
reset
pool tank "pool 'tank' is healthy" "scrub in progress since $(when "$((NOW - 60))")"
printf '%s\n' "$((NOW - 100 * DAY))" > "$ZP/creation-tank"
compare "a scrub that is running is fine" 0
printf '  pool: tank\n state: ONLINE\nconfig:\n' > "$ZP/status-tank"
compare "no scan line at all counts as never scrubbed" 1
reset
pool tank "pool 'tank' is healthy" "scrub in progress"
printf 'zfs-import-tank.service enabled\nzfs-import-gone.service enabled\nzfs-import-.service enabled\n  zfs-import-indented.service enabled\n\n' > "$ZP/unitfiles"
compare "an import unit for a pool that is not listed" 2
touch "$ZP/names.fail"
compare "zpool list fails: no pool is looked at" 0
rm -f "$ZP/names.fail"

echo "-- the SnapRAID layout"
reset
printf 'bulkType = "snapraid"\n' > "$HS_MACHINE_FILE"
compare "the layout without members" 0
printf 'data-01\t4T\tONLINE\tdata\ndata-02\t4T\tONLINE\tdata\nparity-1\t4T\tONLINE\tparity\n' > "$WORK/members"
compare "every member online, a parity disk" 0
printf 'data-01\t4T\tONLINE\tdata\ndata-02\t4T\tMISSING\tdata\nparity-1\t4T\tFAULTED\tparity\n' > "$WORK/members"
compare "members that are not online" 2
printf 'data-01\t4T\tONLINE\tdata\n' > "$WORK/members"
compare "no parity disk" 1
printf 'data-01\t4T\tONLINE\tdata\n\n\t\t\n' > "$WORK/members"
compare "empty lines and empty columns" 1
printf 'data-01\t-\tONLINE\tparity\ndata-03\t\tDEGRADED\tdata\n' > "$WORK/members"
compare "an empty column shifts what read -r takes, awk does not" 1
printf 'data-01 4T ONLINE parity\n' > "$WORK/members"
compare "columns split by spaces are one column" 2
rm -f "$WORK/members"
printf '[pools.store]\nrole = "data"\nkind = "snapraid"\n' > "$HS_MACHINE_FILE"
printf 'data-01\t4T\tONLINE\tdata\n' > "$WORK/members"
compare "the layout from the table pools" 1
printf 'bulkType = "zfs"\n' > "$HS_MACHINE_FILE"
compare "the zfs layout does not ask for members" 0
rm -f "$HS_MACHINE_FILE" "$WORK/members"

echo "-- the SnapRAID scrub (files under /var/lib/snapraid)"
if [ -e /var/lib/snapraid ]; then skip "/var/lib/snapraid exists on this machine: the test does not touch it"
else
  printf 'bulkType = "snapraid"\n' > "$HS_MACHINE_FILE"
  mkdir -p /var/lib/snapraid; trap 'rm -rf /var/lib/snapraid' EXIT
  compare "no members file" 0
  : > /var/lib/snapraid/members
  compare "members, no scrub state, no content file" 0
  printf '%s\n' "$((NOW - 21 * DAY))" > "$HS_SCRUB_STATE"
  compare "a scrub exactly 21 days ago" 0
  printf '%s\n' "$((NOW - 21 * DAY - 1))" > "$HS_SCRUB_STATE"
  compare "a scrub a second older" 1
  printf 'yesterday\n' > "$HS_SCRUB_STATE"; : > /var/lib/snapraid/snapraid.content; touch -d "@$((NOW - 61 * DAY))" /var/lib/snapraid/snapraid.content
  compare "a state that is no time: never scrubbed, the content 61 days old" 1
  touch -d "@$((NOW - 60 * DAY))" /var/lib/snapraid/snapraid.content
  compare "the content exactly 60 days old" 0
  rm -f "$HS_SCRUB_STATE"; touch -d "@$((NOW - 90 * DAY))" /var/lib/snapraid/snapraid.content
  compare "no scrub state, the content 90 days old" 1
  printf '%s\n' "$((NOW - 3 * DAY))" > "$HS_SCRUB_STATE"
  compare "a recent scrub, an old content file" 0
  printf 'bulkType = "zfs"\n' > "$HS_MACHINE_FILE"; rm -f "$HS_SCRUB_STATE"
  compare "not the SnapRAID layout: no check" 0
  rm -rf /var/lib/snapraid; trap - EXIT
fi
rm -f "$HS_MACHINE_FILE" "$HS_SCRUB_STATE"

echo "-- free space"
reset
set_df / 89
compare "the system disk at 89 %" 0
set_df / 90
compare "at 90 %" 1
set_df / 100
compare "at 100 %" 1
printf '%s\n' 'x' > "$DF/_"
compare "a percent that is no number" 0
rm -f "$DF/_"
compare "df fails" 0
printf 'tank\t89%%\nfast\t90%%\nbig\t100%%\nodd\t-\nbare 95\n\nlonely\n' > "$ZP/cap"
compare "pools at 89, 90, 100, no percent, no percent sign, an empty line, no capacity" 3
rm -f "$ZP/cap"
printf 'bulkType = "snapraid"\n' > "$HS_MACHINE_FILE"; export HS_BULK=$WORK/view
set_df "$HS_BULK" 95
compare "the SnapRAID view that is not mounted" 0
printf '%s\n' "$HS_BULK" > "$MOUNTED"
compare "the SnapRAID view mounted and at 95 %" 1
set_df / 91
compare "both full" 2
printf 'bulkType = "zfs"\n' > "$HS_MACHINE_FILE"
compare "the ZFS layout: the pool covers it" 1
rm -f "$HS_MACHINE_FILE" "$MOUNTED"; unset HS_BULK; rm -f "${DF:?}"/*

echo "-- the upload cache (/mnt/bulk/cache)"
if [ -e /mnt/bulk ]; then skip "/mnt/bulk exists on this machine: the test does not touch it"
else
  mkdir -p /mnt/bulk/cache; trap 'rm -rf /mnt/bulk' EXIT
  printf '%s\n' /mnt/bulk/cache > "$MOUNTED"
  set_df /mnt/bulk/cache 95
  compare "full, but nothing in it" 0
  : > /mnt/bulk/cache/fresh.bin
  compare "full with a fresh file" 0
  : > /mnt/bulk/cache/old.bin; touch -d '2 hours ago' /mnt/bulk/cache/old.bin
  compare "full with a file older than an hour" 1
  touch -d '61 minutes ago' /mnt/bulk/cache/old.bin
  compare "a file 61 minutes old" 1
  touch -d '59 minutes ago' /mnt/bulk/cache/old.bin
  compare "a file 59 minutes old" 0
  touch -d '2 hours ago' /mnt/bulk/cache/old.bin; set_df /mnt/bulk/cache 89
  compare "an old file, the cache at 89 %" 0
  set_df /mnt/bulk/cache 95; rm -f "$MOUNTED"
  compare "not mounted" 0
  rm -rf /mnt/bulk; trap - EXIT
fi

echo "-- the order across areas"
reset
pool tank "pool 'tank' is DEGRADED" "none requested"
printf 'DEGRADED\n' > "$ZP/health-tank"; printf '%s\n' "$((NOW - 30 * DAY))" > "$ZP/creation-tank"
printf 'tank\t97%%\n' > "$ZP/cap"; set_df / 92
printf 'bulkType = "snapraid"\n' > "$HS_MACHINE_FILE"; printf 'data-01\t4T\tOFFLINE\tdata\n' > "$WORK/members"
compare "zfs, bulk and space in the order of the script" 6
finish

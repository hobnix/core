#!/usr/bin/env bash
# The capacity check of the health check that Rust has taken over (forecasts, SSD wear, the upload cache backlog; hobnix_core::health, `hobnix health
# problems`) and scripts/health-check.sh --list side by side, over the same readings, fake zpool, df, lsblk and smartctl, the real scripts/forecast.py
# (the script side gets no hobnix, so it does not use the Rust maths) and find, and a pretended time (HS_NOW). The readings of state.db are served by a fake state.sh in a copy of the scripts folder. The script also runs the
# areas that are not ported; the test compares only the lines of the keys of the area under test. The contract is the key and the text of each problem,
# in the same order, byte for byte, and the cache of the SSD wear that both keep.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - HS_CAP_DISKS (the script evaluates the text as shell; the program lists the SSDs with lsblk only);
#   - a volume of size 0 or text that is no number (bash stops with an arithmetic error);
#   - the usage readings of a real state.db (capacity_record writes them; the script that runs every 15 minutes still does);
#   - text that is not UTF-8.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, python3 or off Linux the test is skipped (77).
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE
unset HS_CAP_WARN_DAYS HS_CAP_MIN_FILL HS_CAP_WEAR HS_CAP_WEAR_HIGH HS_CAP_CACHE_HOURS HS_CAP_CACHE HS_CAP_URGENT_DAYS HS_CAP_MIN_DAYS HS_CAP_MIN_SAMPLES HS_CAP_WEAR_TTL HS_CAP_DISKS HS_SMARTCTL
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_ACK_FILE=$WORK/ack HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks
NOW=$HS_NOW
ZP=$WORK/zp; DF=$WORK/df; HIST=$WORK/hist; MOUNTED=$WORK/mounted; SMART=$WORK/smart
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/bin" "$ZP" "$DF" "$HIST" "$SMART" "$WORK/temp"
AREAS='^(forecast|ssd|space:cache-backlog)'

# the scripts folder with a fake state.sh that serves the readings from $HIST/<key with : as _>, and the real forecast.py
cp -R "$SCRIPTS" "$WORK/scripts"
cat > "$WORK/scripts/state.sh" <<FAKE
#!/usr/bin/env bash
[ "\$1" = usage ] && cat "$HIST/\$(printf '%s' "\$2" | tr ':' '_')" 2>/dev/null
exit 0
FAKE
export HS_SCRIPTS=$WORK/scripts
cat > "$WORK/bin/zpool" <<FAKE
#!/usr/bin/env bash
case "\$*" in "list -Hp -o name,alloc,size") cat "$ZP/alloc" 2>/dev/null ;; esac
exit 0
FAKE
cat > "$WORK/bin/df" <<FAKE
#!/usr/bin/env bash
f="$DF/\$(printf '%s' "\$3" | tr '/' '_')"
[ -f "\$f" ] || exit 1
printf 'Used 1B-blocks\n%s\n' "\$(cat "\$f")"
FAKE
cat > "$WORK/bin/mountpoint" <<FAKE
#!/usr/bin/env bash
[ -f "$MOUNTED" ] && grep -qxF -- "\$2" "$MOUNTED"
FAKE
cat > "$WORK/bin/lsblk" <<FAKE
#!/usr/bin/env bash
cat "$WORK/lsblk" 2>/dev/null
FAKE
cat > "$WORK/smartctl" <<FAKE
#!/usr/bin/env bash
f="$SMART/\$(basename "\$2")"
[ -f "\$f" ] || exit 1
cat "\$f"; echo "\$2" >> "$WORK/smart-calls"
FAKE
chmod +x "$WORK/bin/zpool" "$WORK/bin/df" "$WORK/bin/mountpoint" "$WORK/bin/lsblk" "$WORK/smartctl"
export PATH=$WORK/bin:$PATH

reset() { rm -rf "${ZP:?}"/* "${DF:?}"/* "${HIST:?}"/* "${SMART:?}"/*; rm -rf "${WORK:?}/cache"; rm -f "$MOUNTED" "$HS_BACKUP_STATE" "$WORK/lsblk" "$WORK/smart-calls" "$HS_STATE_DIR/wear-cache" "$HS_MACHINE_FILE"; unset HS_SMARTCTL HS_CAP_WEAR_TTL HS_CAP_CACHE; }
compare() {   # compare <what> <number of problems>
  HOBNIX_BIN=/nonexistent bash "$WORK/scripts/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" > "$WORK/sh.out" || true
  [ ! -f "$HS_STATE_DIR/wear-cache" ] || cp "$HS_STATE_DIR/wear-cache" "$WORK/sh.cache"
  rm -f "$HS_STATE_DIR/wear-cache"; [ ! -f "$WORK/cache.in" ] || cp "$WORK/cache.in" "$HS_STATE_DIR/wear-cache"
  "$bin" health problems </dev/null 2>"$WORK/rs.err" | grep -aE "$AREAS" > "$WORK/rs.out" || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 900) | rs $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
  if [ -f "$WORK/sh.cache" ] || [ -f "$HS_STATE_DIR/wear-cache" ]; then
    if cmp -s "$WORK/sh.cache" "$HS_STATE_DIR/wear-cache"; then pass "same wear cache: $1"; else fail "wear cache differs: $1: sh $(cat -A "$WORK/sh.cache" 2>/dev/null | head -c 300) | rs $(cat -A "$HS_STATE_DIR/wear-cache" 2>/dev/null | head -c 300)"; fi
  fi
  rm -f "$WORK/sh.cache" "$HS_STATE_DIR/wear-cache"; [ ! -f "$WORK/cache.in" ] || cp "$WORK/cache.in" "$HS_STATE_DIR/wear-cache"
}
# hist <key> <first used> <last used> <size> [count] [days]: readings that grow in a straight line, the last one at NOW
hist() {
  local n=${5:-9} span=${6:-8}
  awk -v now="$NOW" -v a="$2" -v b="$3" -v s="$4" -v n="$n" -v span="$span" 'BEGIN { for (i = 0; i < n; i++) { f = (n == 1) ? 1 : i / (n - 1); printf "%d\t%d\t%d\n", now - (n - 1 - i) * span * 86400 / (n - 1), a + (b - a) * f, s } }' > "$HIST/$(printf '%s' "$1" | tr ':' '_')"
}
set_df() { printf '%s %s' "$2" "$3" > "$DF/$(printf '%s' "$1" | tr '/' '_')"; }
T=1000000000000

echo "-- forecasts"
reset
compare "no volume, nothing to say" 0
set_df / 700000000000 $T
hist root 600000000000 700000000000 $T
compare "the system disk grows 12.5 GB a day: 24 days left" 1
hist root 640000000000 700000000000 $T
compare "slower growth, 40 days: more than the 30 days of the warning" 0
hist root 400000000000 700000000000 $T 9 8
compare "fast growth: 8 days left, not yet urgent" 1
set_df / 950000000000 $T
hist root 450000000000 950000000000 $T 9 8
compare "95 % full and growing fast: under 7 days, the key is urgent" 1
set_df / 590000000000 $T
hist root 100000000000 590000000000 $T
compare "under 60 % full is not forecast" 0
set_df / 700000000000 $T
hist root 600000000000 700000000000 $T 5 8
compare "too few readings (5 of 6)" 0
hist root 600000000000 700000000000 $T 9 2
compare "readings that span only two days" 0
hist root 700000000000 600000000000 $T
compare "shrinking" 0
hist root 700000000000 700000000000 $T
compare "not growing" 0
set_df / 700000000000 $T; rm -f "$HIST/root"
compare "no readings" 0

echo "-- every kind of volume"
reset
set_df / 700000000000 $T; hist root 600000000000 700000000000 $T
printf 'tank\t900000000000\t$T\nodd\t-\t5\nsmall\t10\t1000\n' | sed "s/\$T/$T/" > "$ZP/alloc"
hist zfs:tank 800000000000 900000000000 $T
compare "a ZFS pool and the system disk, a row with no number, a pool that is nearly empty" 2
printf 'used_pct=85\nstatus=ok\n' > "$HS_BACKUP_STATE"
hist backup 60 85 100 9 8
compare "the backup disk, in percent of 100" 3
printf 'status=ok\n' > "$HS_BACKUP_STATE"
compare "a backup state with no used_pct" 2
printf 'bulkType = "snapraid"\n' > "$HS_MACHINE_FILE"; rm -f "$ZP/alloc"
printf '%s\n' /bulk > "$MOUNTED"; set_df /bulk 800000000000 $T; hist bulk 700000000000 800000000000 $T
compare "the SnapRAID view, mounted" 2
rm -f "$MOUNTED"
compare "the SnapRAID view, not mounted" 1
reset

echo "-- the knobs"
set_df / 700000000000 $T; hist root 600000000000 700000000000 $T
HS_CAP_WARN_DAYS=10 compare "a warning below 10 days only" 0
export HS_CAP_WARN_DAYS=100; hist root 600000000000 700000000000 $T
compare "a warning below 100 days" 1
export HS_CAP_URGENT_DAYS=30
compare "urgent below 30 days" 1
export HS_CAP_MIN_FILL=71
compare "only volumes above 71 % are forecast" 0
unset HS_CAP_WARN_DAYS HS_CAP_URGENT_DAYS HS_CAP_MIN_FILL
export HS_CAP_MIN_SAMPLES=10
compare "ten readings needed" 0
unset HS_CAP_MIN_SAMPLES
export HS_CAP_MIN_DAYS=9
compare "nine days of history needed" 0
unset HS_CAP_MIN_DAYS
reset

echo "-- SSD wear"
export HS_SMARTCTL=$WORK/smartctl
printf 'sda 0 disk\nsdb 0 disk\nsdc 1 disk\nnvme0n1 0 disk\nsr0 0 rom\nsdd 0 disk\n' > "$WORK/lsblk"
printf 'ID# ATTRIBUTE_NAME\nPercentage Used:                    79%%\n' > "$SMART/sda"
printf 'Percentage Used:                    80%%\n' > "$SMART/sdb"
printf 'Percentage Used:                    95%%\n' > "$SMART/nvme0n1"
printf 'nothing about wear here\n' > "$SMART/sdc"
compare "79, 80 and 95 %: only the SSDs of type disk; sdd has no smartctl output" 2
printf '177 Wear_Leveling_Count     0x0013   020   020   000    Pre-fail  Always       -       2\n' > "$SMART/sda"
compare "a SATA SSD with 20 left of its wear indicator" 3
printf 'Percentage Used: 100%%\n' > "$SMART/sda"
compare "100 %" 3
printf 'Percentage Used: 150%%\n' > "$SMART/sda"
compare "150 % counts as 100" 3
printf 'Percentage Used: 79%%\n' > "$SMART/sda"
export HS_CAP_WEAR=50 HS_CAP_WEAR_HIGH=90
compare "other limits: 50 and 90" 3
unset HS_CAP_WEAR HS_CAP_WEAR_HIGH
rm -f "$SMART/nvme0n1" "$SMART/sdb"
compare "smartctl fails for two" 0

echo "-- the kept readings of the wear"
printf 'Percentage Used: 85%%\n' > "$SMART/sda"; printf 'Percentage Used: 97%%\n' > "$SMART/sdb"
printf 'sda 0 disk\nsdb 0 disk\n' > "$WORK/lsblk"
export HS_CAP_WEAR_TTL=3600
rm -f "$WORK/cache.in"
compare "asked and kept for an hour (the cache file is written)" 2
printf 'sda\t%s\t10\nsdb\t%s\t-\nold\t%s\t99\nbad\tx\t99\n' "$((NOW - 100))" "$((NOW - 3599))" "$((NOW - 99999))" > "$WORK/cache.in"; cp "$WORK/cache.in" "$HS_STATE_DIR/wear-cache"
compare "a fresh reading of 10 % is used, a dash too, the disk is not asked" 0
printf 'sda\t%s\t99\nsdb\t%s\t10\n' "$((NOW - 3600))" "$((NOW - 3601))" > "$WORK/cache.in"; cp "$WORK/cache.in" "$HS_STATE_DIR/wear-cache"
compare "readings of exactly an hour or older are asked again" 2
printf 'sda\t%s\t99\nsdb\t%s\t97\n' "$((NOW - 10))" "$((NOW - 10))" > "$WORK/cache.in"; cp "$WORK/cache.in" "$HS_STATE_DIR/wear-cache"
compare "fresh readings of 99 and 97" 2
rm -f "$WORK/cache.in" "$HS_STATE_DIR/wear-cache"; unset HS_CAP_WEAR_TTL
reset

echo "-- the upload cache backlog"
export HS_CAP_CACHE=$WORK/cache; mkdir -p "$HS_CAP_CACHE"
compare "an empty cache" 0
: > "$HS_CAP_CACHE/new.bin"; touch -d "@$((NOW - 10))" "$HS_CAP_CACHE/new.bin"
compare "a file of ten seconds" 0
: > "$HS_CAP_CACHE/old.bin"; touch -d "@$((NOW - 48 * 3600))" "$HS_CAP_CACHE/old.bin"
compare "a file of exactly 48 hours" 1
touch -d "@$((NOW - 48 * 3600 + 1))" "$HS_CAP_CACHE/old.bin"
compare "a second less is still written as 48.0" 1
touch -d "@$((NOW - 172656))" "$HS_CAP_CACHE/old.bin"
compare "47.96 hours is written as 48.0 and counts" 1
touch -d "@$((NOW - 171000))" "$HS_CAP_CACHE/old.bin"
compare "47.5 hours does not" 0
touch -d "@$((NOW - 172656))" "$HS_CAP_CACHE/old.bin"
mkdir -p "$HS_CAP_CACHE/sub/deeper"; : > "$HS_CAP_CACHE/sub/deeper/older.bin"; touch -d "@$((NOW - 100 * 3600))" "$HS_CAP_CACHE/sub/deeper/older.bin"
compare "the oldest file in a folder below, 100 hours" 1
touch -d "@$((NOW + 3600))" "$HS_CAP_CACHE/sub/deeper/older.bin" "$HS_CAP_CACHE/old.bin"
compare "files from the future" 0
export HS_CAP_CACHE_HOURS=1; touch -d "@$((NOW - 7200))" "$HS_CAP_CACHE/old.bin"
compare "a limit of one hour" 1
unset HS_CAP_CACHE_HOURS
rm -rf "${HS_CAP_CACHE:?}"; compare "a folder that is not there" 0
unset HS_CAP_CACHE

echo "-- the order across the parts"
reset
export HS_SMARTCTL=$WORK/smartctl; export HS_CAP_CACHE=$WORK/cache; mkdir -p "$HS_CAP_CACHE"
set_df / 700000000000 $T; hist root 600000000000 700000000000 $T
printf 'sda 0 disk\n' > "$WORK/lsblk"; printf 'Percentage Used: 96%%\n' > "$SMART/sda"
: > "$HS_CAP_CACHE/old.bin"; touch -d "@$((NOW - 60 * 3600))" "$HS_CAP_CACHE/old.bin"
compare "a forecast, a worn SSD and a backlog in the order of the script" 3
finish

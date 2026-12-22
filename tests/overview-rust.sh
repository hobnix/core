#!/usr/bin/env bash
# `hobnix overview` (hobnix_core::ops::overview) and `scripts/overview-status.sh` (`hs sys status`) side by side, over the same fake sources: the
# scripts it starts (unlock, jobs, share-cache, disk-health, monitor), a fake incus and a fake state-db.py in a copy of the scripts folder, the
# state folder and the repository. The contract is the lines, their order and the exit code, byte for byte. The age of the last backup is taken
# from the clock when it runs (the script and the program a second apart): the test lets the age differ by up to two seconds.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a time of the last backup that is no plain number (bash does the sum: octal, an identifier, a syntax error);
#   - an incus that prints states in a language other than the one of the script (both read RUNNING / Running);
#   - sources that take longer than the limit of two minutes of the program.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, git, python3 or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v git >/dev/null 2>&1 || { echo "  skip  needs git"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_PYTHON HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_CALLER=test
DATA=$WORK/data; mkdir -p "$DATA" "$WORK/state" "$WORK/bin"
cp -R "$SCRIPTS" "$WORK/scripts"
export HS_SCRIPTS=$WORK/scripts HS_STATE_DIR=$WORK/state HS_LOCKED_MARKER=$WORK/locked HS_SNAPRAID_CONF=$WORK/snapraid.conf
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_MACHINE_FILE=$WORK/machine.toml HS_REPO=$WORK/repo HS_INCUS=$WORK/bin/incus
export HS_UNLOCK=$WORK/unlock HS_JOBS=$WORK/jobs HS_SHARE_CACHE=$WORK/cache HS_DISK_HEALTH=$WORK/health HS_MONITOR=$WORK/monitor
for pair in unlock:crypt jobs:jobs cache:cache health:smart monitor:disks; do
  printf '#!/usr/bin/env bash\ncat "%s/%s" 2>/dev/null\n' "$DATA" "${pair##*:}" > "$WORK/${pair%%:*}"
done
printf '#!/usr/bin/env python3\nimport sys\nif sys.argv[1:] == ["disk-events", "1"]:\n    sys.stdout.write(open("%s/event").read() if __import__("os").path.exists("%s/event") else "")\n' "$DATA" "$DATA" > "$WORK/scripts/state-db.py"
cat > "$WORK/bin/incus" <<FAKE
#!/usr/bin/env bash
case " \$* " in
  *" json "*) cat "$DATA/inst.json" 2>/dev/null || echo '[]' ;;
  *" csv "*) cat "$DATA/inst.csv" 2>/dev/null ;;
esac
exit 0
FAKE
chmod +x "$WORK/unlock" "$WORK/jobs" "$WORK/cache" "$WORK/health" "$WORK/monitor" "$WORK/bin/incus"
export PATH=$WORK/bin:$PATH

reset() { rm -rf "${DATA:?}"/* "${WORK:?}/state"/* "$WORK/locked" "$WORK/snapraid.conf" "$WORK/bulk-type" "$WORK/machine.toml" "$WORK/repo"; }
put() { printf '%b' "$2" > "$DATA/$1"; }
compare() {   # compare <what> <lines>
  bash "$WORK/scripts/overview-status.sh" </dev/null >"$WORK/sh.out" 2>/dev/null; echo $? > "$WORK/sh.rc"
  "$bin" overview </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err"; echo $? > "$WORK/rs.rc"
  # the age of the backup may differ by the seconds between the two runs
  python3 - "$WORK/sh.out" "$WORK/rs.out" <<'PY'
import re, sys
a, b = (open(p).read() for p in sys.argv[1:3])
m = re.search(r"^backup\t\w+\t(\d+)$", a, re.M), re.search(r"^backup\t\w+\t(\d+)$", b, re.M)
if all(m) and abs(int(m[0].group(1)) - int(m[1].group(1))) <= 2:
    b = b.replace(m[1].group(0), m[0].group(0))
open(sys.argv[2], "w").write(b)
PY
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | tr '\n' ' ' | head -c 1200) | rs $(cat -A "$WORK/rs.out" | tr '\n' ' ' | head -c 1200) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: lines" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}

echo "-- nothing"
reset
compare "no source, no repository" 1

echo "-- the backup"
reset
printf 'status=ok\nlast_ok=%s\n' "$(( $(date +%s) - 100 ))" > "$WORK/state/backup.state"
compare "a good backup" 2
printf 'status=failed\nlast_ok=%s\nx=a=b\n' "$(( $(date +%s) - 5000 ))" > "$WORK/state/backup.state"
compare "a failed try after a good one" 2
printf 'last_ok=%s' "$(( $(date +%s) - 7 ))" > "$WORK/state/backup.state"
compare "no status, no newline" 2
printf 'status=ok\nlast_ok=\n' > "$WORK/state/backup.state"
compare "no time of a good backup" 2
: > "$WORK/state/backup.state"
compare "an empty file: new" 2
printf 'status=a=b\nstatus=other\nlast_ok=5=6\n' > "$WORK/state/backup.state"
compare "the second field of an = line" 2

echo "-- encryption"
reset
put crypt 'Pool tank: LOCKED\n'
compare "locked" 2
put crypt 'Pool tank: LOCKED (not yet of this server)\n'
compare "locked, but not of this server" 1
put crypt 'Nothing encrypted here\n'
compare "nothing encrypted" 2
put crypt 'vault is open\n'
compare "open" 2
put crypt 'something else\n'
compare "no word known" 1
: > "$WORK/locked"
compare "the marker of a locked boot" 2
put crypt 'Nothing encrypted\n'
compare "the marker wins" 2
rm -f "$WORK/locked"

echo "-- the timers"
reset
put jobs 'hs-bulk-scrub.service\tx\tlast scrub\tnext scrub\tok\nhs-bulk-sync.service\tx\tlast sync\tnext sync\tfailed\nhs-other.service\tx\ta\tb\tc\nhs-bulk-sync.service\tx\tagain\tnow\tok\n'
compare "two units, one twice, one that is not asked" 4
put jobs 'hs-bulk-sync.service\n\t\nhs-bulk-scrub.service\tx\tonly\n'
compare "short rows" 3
printf 'snapraid\n' > "$WORK/bulk-type"
put jobs 'hs-bulk-sync.service\tx\tlast sync\tnext sync\tok\nhs-bulk-scrub.service\tx\tlast\tnext\tfailed\n'
compare "SnapRAID without a parity disk" 3
printf 'parity /mnt/p/parity\ncontent /x\n' > "$WORK/snapraid.conf"
compare "SnapRAID with a parity disk" 3
printf '  parity /mnt/p\n' > "$WORK/snapraid.conf"
compare "a parity line that does not start the line" 3
printf 'zfs\n' > "$WORK/bulk-type"
compare "another kind of pool" 3

echo "-- the upload cache"
reset
put cache 'Upload cache\n  On the SSD pool: 12 GB of 100 GB (12.0%)\n'
compare "a cache" 2
put cache 'x On the SSD pool:   1 GB (a) (3.5%) tail (7%)\nOn the SSD pool: second\n'
compare "the last of several, the first line" 2
put cache 'On the SSD pool: 1 GB without a percent\n'
compare "no percent" 2
put cache 'On the SSD pool: 1 GB (%)\n'
compare "an empty percent" 2
put cache 'On the SSD pool:   \nno cache here\n'
compare "nothing after the words" 1
put cache 'no cache here\n'
compare "no pool line" 1

echo "-- the disks"
reset
put smart 'sda\t-\t-\tm\tOK\nsdb\t-\t-\tm\tBAD\nsdc\t-\t-\tm\tWATCH\nshort\tx\n'
compare "three rated disks, a short row" 2
put smart 'sda\t-\t-\tm\tOK\n'
compare "all fine" 2
put smart 'x\ty\n'
compare "no row with five fields" 2
put disks 'sda\t1\tssd\tdata\t41\nsdb\t1\thdd\tdata\t47\nsdc\t1\thdd\tdata\t47\nsdd\t1\thdd\tdata\t-\nsde\t1\thdd\tdata\t0\nsdf\t1\thdd\tdata\t4x\n'
compare "the hottest disk: the first of two equal ones" 3
put disks 'sde\t1\thdd\tdata\t0\nsdd\t1\thdd\tdata\t-\n'
compare "no disk above zero" 2

echo "-- the instances"
reset
printf 'RUNNING\nSTOPPED\nRUNNING\nFROZEN\n' > "$DATA/inst.csv"
printf '[{"name":"a","type":"container","status":"Running","expanded_devices":{}},{"name":"b","type":"container","status":"Stopped","expanded_devices":{}},{"name":"c","type":"container","status":"Running","expanded_devices":{}},{"name":"d","type":"container","status":"Frozen","expanded_devices":{}}]\n' > "$DATA/inst.json"
compare "two of four run" 2
printf 'STOPPED\n' > "$DATA/inst.csv"
printf '[{"name":"b","type":"container","status":"Stopped","expanded_devices":{}}]\n' > "$DATA/inst.json"
compare "none runs" 2
rm -f "$DATA/inst.csv" "$DATA/inst.json"
compare "no instance" 1

echo "-- the last disk event and the version"
reset
put event '2026-12-01 10:00\tplugged in\tdisk sda (WD Red)\n'
compare "an event" 2
put event '2026-12-01 10:00\ttaken out\ta\tb\tc\n\n'
compare "an event with more columns" 2
put event 'lonely\n'
compare "a row with one column" 2
rm -f "$DATA/event"
mkdir -p "$WORK/repo"; git -C "$WORK/repo" init -q; git -C "$WORK/repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m x; git -C "$WORK/repo" tag v1.2.3
compare "a tag" 1
git -C "$WORK/repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m y
compare "a commit after a tag" 1
rm -rf "$WORK/repo"; mkdir -p "$WORK/repo"; printf 'v0.9.9' > "$WORK/repo/.hobnix-version"
compare "the version an install kept" 1
printf 'not a version\nmore\n' > "$WORK/repo/.hobnix-version"
compare "a kept version with odd words" 1
rm -rf "$WORK/repo"
finish

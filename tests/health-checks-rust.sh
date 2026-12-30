#!/usr/bin/env bash
# The checks of the health check that Rust has taken over (hobnix_core::health, `hobnix health problems`) and scripts/health-check.sh --list side by
# side, area by area: the disk self-tests, disks taken out by hand, recoveries, failed services, temporary disks, locked storage, the backup, the UPS and the entries that
# run out on a date. Both read the same state files and the
# same pretended time (HS_NOW). The script also runs the areas that are not ported; the test makes them silent where it can and compares only the
# lines of the keys of the areas under test. The contract is the key and the text of each problem, in the same order, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a state file value that is not a whole number of seconds where one is read (bash stops with an arithmetic error, the program skips the check);
#   - a key twice in backup.state or selftest.state (the script holds both lines in one text, the program takes the first);
#   - a marker file with more than one line or more than 4096 bytes, and text that is not UTF-8;
#   - the order of file names when the locale sorts differently from the bytes (the test runs with LC_ALL=C);
#   - files that cannot be read as root;
#   - a tab inside a problem text (an expiry hint with a tab in it): the script's --list splits the text at it, so the comparison cannot hold it;
#   - a server without systemctl (the test always has the fake first on the PATH);
#   - a mount that mountpoint(1) sees and the fake of the test does not: the test puts a fake `mountpoint` first on the PATH that says yes for the folders in a list.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_NOW=1800000000 HS_CALLER=test
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/selftest.state
export HS_UPS_CONF=$WORK/ups.conf HS_UPSC=$WORK/upsc HS_EXPIRY_TODAY=2026-10-11 HS_MOUNTED=$WORK/mounted
export HS_HEALTH_STATE=$WORK/h.state HS_ACK_FILE=$WORK/ack HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_SINCE_FILE=$WORK/since
NOW=$HS_NOW; DAY=86400
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp" "$WORK/bin"
# a fake systemctl: list-units prints the units of $WORK/units (name and state per line) that match a pattern argument, is-failed says yes for the units whose
# state there is failed (listed or not)
cat > "$WORK/bin/systemctl" <<FAKE
#!/usr/bin/env bash
f="$WORK/units"
case "\$1" in
  list-units) shift; pats=(); for a in "\$@"; do case "\$a" in -*) ;; *) pats+=("\$a") ;; esac; done
    while read -r n st; do [ -n "\$n" ] || continue; for p in "\${pats[@]}"; do [[ \$n == \$p ]] && { printf '%s loaded %s %s Some description\\n' "\$n" "\$st" "\$st"; break; }; done; done < "\$f" ;;
  is-failed) while read -r n st; do [ "\$n" = "\$3" ] && [ "\$st" = failed ] && exit 0; done < "\$f"; exit 1 ;;
esac
FAKE
chmod +x "$WORK/bin/systemctl"; : > "$WORK/units"
# a fake mountpoint: yes for the folders named in the file $HS_MOUNTED (one per line, with the trailing slash the script gives); a fake upsc that prints $WORK/upsc.out
printf '#!/usr/bin/env bash\n[ "$1" = -q ] && [ -f "%s" ] && grep -qxF -- "$2" "%s"\n' "$HS_MOUNTED" "$HS_MOUNTED" > "$WORK/bin/mountpoint"
printf '#!/usr/bin/env bash\n[ -f "%s/upsc.out" ] || exit 1\ncat "%s/upsc.out"\n' "$WORK" "$WORK" > "$HS_UPSC"
chmod +x "$WORK/bin/mountpoint" "$HS_UPSC"
export PATH=$WORK/bin:$PATH
AREAS='^(selftest|detached|recovering|unit|temp|storage|backup|ups|expiry):'

reset() { rm -rf "${HS_STATE_DIR:?}" "${HS_RUN_DIR:?}" "${HS_TEMP_ROOT:?}" "$HS_BACKUP_STATE" "$HS_SELFTEST_STATE" "$HS_ACK_FILE" "$HS_HEALTH_STATE" "$HS_UPS_CONF" "$WORK/upsc.out" "$HS_MOUNTED"; mkdir -p "$HS_TEMP_ROOT"; mkdir -p "$HS_STATE_DIR/detached" "$HS_STATE_DIR/recovering" "$HS_RUN_DIR"; }
compare() {   # compare <what> <number of problems>
  bash "$SCRIPTS/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" > "$WORK/sh.out" || true
  "$bin" health problems </dev/null 2>"$WORK/rs.err" > "$WORK/rs.out"; echo "$?" > "$WORK/rs.rc"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && [ "$(cat "$WORK/rs.rc")" = 0 ]; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}

echo "-- nothing set"
reset
compare "no state files" 0

echo "-- locked storage"
touch "$HS_RUN_DIR/storage-locked"
compare "the marker is there" 1
rm -f "$HS_RUN_DIR/storage-locked"

echo "-- self-tests"
printf 'short=%s\nlong=%s\n' "$((NOW - 14 * DAY))" "$((NOW - 45 * DAY))" > "$HS_SELFTEST_STATE"
compare "exactly 14 and 45 days are fine" 0
printf 'short=%s\nlong=%s\n' "$((NOW - 14 * DAY - 1))" "$((NOW - 45 * DAY - 1))" > "$HS_SELFTEST_STATE"
compare "a second more is a problem, each with its days" 2
printf 'short=%s\n' "$((NOW - 30 * DAY))" > "$HS_SELFTEST_STATE"
compare "only the short one" 1
printf 'long=%s\nshort=\nother=1\n' "$((NOW - 60 * DAY))" > "$HS_SELFTEST_STATE"
compare "an empty value is no value" 1
printf 'short=%s' "$((NOW - 20 * DAY))" > "$HS_SELFTEST_STATE"
compare "no newline at the end" 1
rm -f "$HS_SELFTEST_STATE"

echo "-- detached disks and recoveries"
printf '%s\n' "$((NOW - 7200))" > "$HS_STATE_DIR/detached/sdb"
printf '%s\n' "$((NOW - 7201))" > "$HS_STATE_DIR/detached/sdc"
printf '%s' "$((NOW - 86400 * 3))" > "$HS_STATE_DIR/detached/sdd"
printf 'later\n' > "$HS_STATE_DIR/detached/sde"
printf '%s\n' "$((NOW - 99999))" > "$HS_STATE_DIR/detached/.hidden"
mkdir -p "$HS_STATE_DIR/detached/adir"
compare "detached: 7200 s is fine, a second more is not; text, hidden files and folders are skipped" 2
for n in rec1 rec2 rec3 rec4; do : > "$HS_STATE_DIR/recovering/$n"; done
touch -d "@$((NOW - 3 * DAY))" "$HS_STATE_DIR/recovering/rec1"
touch -d "@$((NOW - 3 * DAY - 1))" "$HS_STATE_DIR/recovering/rec2"
touch -d "@$((NOW - 10 * DAY))" "$HS_STATE_DIR/recovering/rec3"
touch -d "@$((NOW + 5 * DAY))" "$HS_STATE_DIR/recovering/rec4"
compare "recoveries: three days exactly is fine, the days are counted" 4
rm -rf "${HS_STATE_DIR:?}/detached" "${HS_STATE_DIR:?}/recovering"; mkdir -p "$HS_STATE_DIR/detached" "$HS_STATE_DIR/recovering"

echo "-- backup"
b() { printf '%b' "$1" > "$HS_BACKUP_STATE"; }
b "last_ok=$NOW\nstatus=ok\nused_pct=40\n"
compare "a fresh backup" 0
b "last_ok=$((NOW - 129600))\nstatus=ok\n"
compare "36 hours exactly is fine" 0
b "last_ok=$((NOW - 129601))\nstatus=ok\n"
compare "a second more is stale" 1
b "last_ok=$((NOW - 400000))\nstatus=failed\n"
compare "stale and failed" 2
b "status=ok\n"
compare "never finished" 1
b "status=new\n"
compare "new: not yet run, nothing to report" 0
b ""
compare "an empty state file" 1
b "last_ok=$NOW\nstatus=ok\ndrill_ok=$((NOW - 45 * DAY))\ndrill_ct_ok=$((NOW - 90 * DAY))\n"
compare "drills exactly at their limits" 0
b "last_ok=$NOW\nstatus=ok\ndrill_ok=$((NOW - 45 * DAY - 1))\ndrill_ct_ok=$((NOW - 90 * DAY - 1))\n"
compare "drills a second over" 2
b "last_ok=$NOW\nstatus=ok\nfirst_ok=$((NOW - 46 * DAY))\n"
compare "no drill yet, the first backup older than 45 days" 1
b "last_ok=$NOW\nstatus=ok\nfirst_ok=$((NOW - 46 * DAY))\ndrill_ok=$NOW\n"
compare "a drill that worked beats the first backup" 0
b "last_ok=$NOW\nstatus=ok\nfirst_ok=$((NOW - 45 * DAY))\n"
compare "the first backup exactly 45 days ago" 0
b "last_ok=$NOW\nstatus=ok\noffsite=1\n"
compare "an off-site copy that never ran" 1
b "last_ok=$NOW\nstatus=ok\noffsite=1\noffsite_ok=$((NOW - 259200))\n"
compare "an off-site copy exactly 3 days old" 0
b "last_ok=$NOW\nstatus=ok\noffsite=1\noffsite_ok=$((NOW - 259201))\n"
compare "an off-site copy a second older" 1
b "last_ok=$NOW\nstatus=ok\noffsite=0\n"
compare "off-site not asked for" 0
b "last_ok=$NOW\nstatus=ok\nused_pct=84\n"
compare "84 % full" 0
b "last_ok=$NOW\nstatus=ok\nused_pct=85\n"
compare "85 % full" 1
b "last_ok=$NOW\nstatus=ok\nused_pct=100"
compare "100 % and no newline at the end" 1
b "last_ok=$((NOW + 3600))\nstatus=ok\n"
compare "a backup in the future" 0
b "last_ok=$((NOW - 100 * DAY))\nstatus=failed\ndrill_ok=$((NOW - 50 * DAY))\ndrill_ct_ok=$((NOW - 100 * DAY))\noffsite=1\nused_pct=99\n"
compare "everything at once, in the order of the script" 6
rm -f "$HS_BACKUP_STATE"

echo "-- failed services"
unit() { printf '%b' "$1" > "$WORK/units"; }
unit "hs-backup.service failed\nhs-health.service active\nhs-sync.service inactive\nzfs-import-tank.service failed\nzfs-scrub.service failed\nzfs-scrub-weekly.service active\ndocker.service failed\nincus.service active\ntraefik.service failed\nother.service failed\n"
compare "failed jobs, ZFS and container services are reported, active and other ones not" 5
unit "bulk-mount.service failed\nsamba-smbd.service failed\n"
compare "the two services the shares depend on are asked for even when not listed" 2
unit "hs-x.service failed\nzfs-import-x.service failed\nbulk-mount.service failed\n"
compare "the order: jobs, ZFS, bulk-mount" 3
: > "$WORK/units"
compare "nothing failed" 0

echo "-- temporary disks"
mkdir -p "$HS_TEMP_ROOT"/{old,edge,fresh,byhand,notmounted,.hidden}; : > "$HS_TEMP_ROOT/afile"
printf '%s\n' "$HS_TEMP_ROOT/old/" "$HS_TEMP_ROOT/edge/" "$HS_TEMP_ROOT/fresh/" "$HS_TEMP_ROOT/byhand/" "$HS_TEMP_ROOT/.hidden/" > "$HS_MOUNTED"
printf '%s\n' "$((NOW - 3 * DAY))" > "$HS_RUN_DIR/temp-old.since"
printf '%s' "$((NOW - 2 * DAY))" > "$HS_RUN_DIR/temp-edge.since"
printf '%s\n' "$((NOW - 2 * DAY + 1))" > "$HS_RUN_DIR/temp-fresh.since"
printf '%s\n' "$((NOW - 9 * DAY))" > "$HS_RUN_DIR/temp-notmounted.since"
compare "mounted for 3 days, exactly 2, just under 2; not by hs, not mounted, hidden, a file" 2
printf '%s\n' "$((NOW + 5 * DAY))" > "$HS_RUN_DIR/temp-old.since"
compare "a time in the future" 1
printf 'a\nb\n' > "$HS_RUN_DIR/temp-old.since"
compare "a since file with two lines is not a time" 1
rm -rf "${HS_TEMP_ROOT:?}" "$HS_MOUNTED"; mkdir -p "$HS_TEMP_ROOT"; rm -f "$HS_RUN_DIR"/temp-*

echo "-- the UPS"
compare "no UPS set up" 0
printf 'name=ups\n' > "$HS_UPS_CONF"
compare "set up, the driver is down" 1
printf 'ups.status: OL\nbattery.charge: 100\n' > "$WORK/upsc.out"
compare "on mains power" 0
printf 'ups.status: OB DISCHRG\nbattery.charge: 77\n' > "$WORK/upsc.out"
compare "on battery with its charge" 1
printf 'ups.status: OB LB\nbattery.charge: 7\n' > "$WORK/upsc.out"
compare "low battery" 1
printf 'ups.status: OL RB\n' > "$WORK/upsc.out"
compare "replace the battery" 1
printf 'ups.status: OB DISCHRG LB RB\n' > "$WORK/upsc.out"
compare "low and replace" 2
printf 'ups.status: OL\n' > "$WORK/upsc.out"; : > "$HS_UPS_CONF"
compare "an empty settings file" 0
rm -f "$HS_UPS_CONF" "$WORK/upsc.out"

echo "-- things that run out on a date"
printf 'far\t2028-01-01\t\nsoon\t2026-10-25\tmake a new token\ndue\t2026-10-15\t\nold\t2026-10-01\tpay\nbad\t2026-13-45\thow\n' > "$HS_STATE_DIR/expiry"
compare "each stage, with and without a renew hint" 4
printf 'edge30\t2026-11-10\t\nedge31\t2026-11-11\t\nedge7\t2026-10-18\t\nedge8\t2026-10-19\t\ntoday\t2026-10-11\t\nyesterday\t2026-10-10\t\n' > "$HS_STATE_DIR/expiry"
compare "the edges: 30, 31, 7, 8, 0 and -1 days" 5
printf 'nodate\nempty\t\thow\n# comment\t2026-10-12\t\n\tlead\t2026-10-12\thow\nlast\t2026-10-12\tno newline' > "$HS_STATE_DIR/expiry"
compare "lines read -r shifts: no date, tabs in front, comments, no final newline" 2
printf 'name with spaces\t2026-10-12\tnote with spaces\n' > "$HS_STATE_DIR/expiry"
compare "spaces in the name and in the hint" 1
: > "$HS_STATE_DIR/expiry"
compare "an empty list" 0
rm -f "$HS_STATE_DIR/expiry"

echo "-- the order across areas"
touch "$HS_RUN_DIR/storage-locked"
b "last_ok=$((NOW - 200000))\nstatus=failed\n"
printf 'short=%s\n' "$((NOW - 20 * DAY))" > "$HS_SELFTEST_STATE"
printf '%s\n' "$((NOW - 99999))" > "$HS_STATE_DIR/detached/sdx"
mkdir -p "$HS_TEMP_ROOT/t1"; echo "$HS_TEMP_ROOT/t1/" > "$HS_MOUNTED"; echo "$((NOW - 5 * DAY))" > "$HS_RUN_DIR/temp-t1.since"
printf 'name=ups\n' > "$HS_UPS_CONF"; printf 'ups.status: OB LB\n' > "$WORK/upsc.out"
printf 'old\t2026-10-01\t\n' > "$HS_STATE_DIR/expiry"
unit "hs-backup.service failed\n"
compare "selftest, detached, services, temp, locked, backup, ups and expiry in one run" 9
finish

#!/usr/bin/env bash
# hs mac, hs share add --ct and the instance lock (#1339, ADR 0038 JR38): scripts/mac.sh locks only an instance whose MAC still has to be
# pinned, one at a time, and a busy one never stops the others; a timer waits 30 minutes for the whole run. scripts/create-share.sh locks
# the instance of --ct before anything is made and changes it through ict; without --ct it locks nothing. The web's "Pin MACs" and its add
# of a share that is mounted into an instance say which command is in the way. Real flock (Linux only). Fake incus and zfs: no root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! real_flock; then skip "no flock or no /proc/self/fdinfo (Linux only): share-mac-instance-lock not run"; finish; exit $?; fi
have jq || { skip "the instance lock tests of hs mac and hs share add need jq"; finish; exit $?; }

export HS_LANG=en HS_PLAIN=1 HS_STATE_DIR=$WORK/state HS_BULK=$WORK/bulk HS_FAST=$WORK/fast HS_BULK_TYPE_FILE=$WORK/bulk-type
export HS_MACHINE_FILE=$WORK/no-machine.toml HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_LIVE_LOG=$WORK/live.log HS_AUDIT_OFF=1
unset HS_CALLER HS_GUIDED_TTY HS_ILOCK_HELD HS_JOB_ID HS_JOB_UNIT HS_JOB_PID HS_OWNER HS_CREATE_SHARE HS_MAC
BIN=$WORK/bin; S=$WORK/repo/scripts
export LOG=$WORK/calls.log LOCKS=$WORK/locks.log WORK
mkdir -p "$BIN" "$HS_STATE_DIR" "$HS_BULK/shares/media" "$HS_BULK/sensitive" "$HS_FAST" "$WORK/repo"
cp -r "$SCRIPTS" "$S"
printf '#!/usr/bin/env bash\nexit 0\n' > "$S/sync-shares.sh"

# is the instance locked now
cat > "$BIN/state-of" <<'FAKE'
#!/usr/bin/env bash
if [ -e "$HS_ILOCK_DIR/instance/$1" ] && ! flock -n -x "$HS_ILOCK_DIR/instance/$1" true; then echo locked; else echo free; fi
FAKE
# Every call is written down. For a change also: is the instance locked now, and did it come through ict (HS_ILOCK_VIA).
# $WORK/pinned/<name>: the MAC is pinned. $WORK/nomac/<name>: never started. $WORK/race/<name>: another command pins it after the first look.
cat > "$BIN/incus" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >> "$LOG"
changed() { echo "$1 $(state-of "$1") via=${HS_ILOCK_VIA:-0} :: $2" >> "$LOCKS"; }
case "$*" in
  "list -c n -f csv") printf 'db\nweb\nzed\n' ;;
  "info nope") exit 1 ;;
  "config device get "*" eth0 hwaddr")
    if [ -e "$WORK/pinned/$4" ]; then echo 00:16:3e:00:00:01; exit 0; fi
    [ ! -e "$WORK/race/$4" ] || : > "$WORK/pinned/$4"
    exit 1 ;;
  "config device get "*) exit 1 ;;
  "config get "*" volatile.eth0.hwaddr") [ -e "$WORK/nomac/$3" ] || echo 00:16:3e:00:00:02 ;;
  "config get "*" volatile.idmap.current") echo '[{"Isuid":true,"Isgid":true,"Nsid":0,"Hostid":1000000,"Maprange":65536}]' ;;
  "config device override "*) changed "$4" "$*"; : > "$WORK/pinned/$4" ;;
  "config device add "*) changed "$4" "$*" ;;
  "config set "*) changed "$3" "$*" ;;
esac
exit 0
FAKE
cat > "$BIN/zfs" <<'FAKE'
#!/usr/bin/env bash
echo "zfs $*" >> "$LOG"
case "$1" in list) exit 1 ;; create) for last in "$@"; do :; done; mkdir -p "$HS_BULK/${last#bulk/}" ;; esac
exit 0
FAKE
for c in chown chmod; do printf '#!/usr/bin/env bash\necho "%s $*" >> "$LOG"\n' "$c" > "$BIN/$c"; done
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/mountpoint"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/net"
printf '#!/usr/bin/env bash\necho "systemd-run $*" >> "$LOG"\n' > "$BIN/systemd-run"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/systemctl"
/usr/bin/chmod +x "$BIN"/*
export PATH="$BIN:$PATH" HS_INCUS=$BIN/incus HS_SYSTEMCTL=$BIN/systemctl

fresh() {
  : > "$LOG"; : > "$LOCKS"; rm -rf "$WORK/pinned" "$WORK/nomac" "$WORK/race"; mkdir -p "$WORK/pinned" "$WORK/nomac" "$WORK/race"
  rm -f "$HS_LOCK_ADMIN"; rc=0
}
run_() { rc=0; out=$(timeout 60 "$@" </dev/null 2>&1) || rc=$?; }
mac() { run_ bash "$S/mac.sh" "$@"; }
share() { run_ bash "$S/create-share.sh" "$@"; }
no_changes() { [ ! -s "$LOCKS" ]; }
no_calls() { [ ! -s "$LOG" ]; }
all_under_lock() { [ -s "$LOCKS" ] && ! grep -qv ' locked via=1 :: ' "$LOCKS"; }
pinned() { grep -q "^$1 locked via=1 :: config device override $1 eth0 hwaddr=" "$LOCKS"; }
untouched() { ! grep -q "^$1 " "$LOCKS"; }
# hold <holder function> <instance>: HOLDER_BUSY is the refusal that names it
hold() {
  "$1" "$2"
  [ "$1" != hold_instance ] || HOLDER_BUSY=${HOLDER_BUSY_JOB/\'web\'/\'$2\'}
}
# a second holder beside hold_instance, until $WORK/second.keep is gone
hold_second() {   # hold_second <instance>
  : > "$WORK/second.keep"; rm -f "$WORK/second.ready"
  timeout 60 bash "$S/lib/ilock.sh" run "$1" -- bash -c ': >"$WORK/second.ready"; for _ in {1..500}; do [ -e "$WORK/second.keep" ] || break; sleep 0.1; done' >/dev/null 2>&1 &
  SECOND=$!
  local _i
  for _i in {1..100}; do [ ! -e "$WORK/second.ready" ] || return 0; sleep 0.1; done
  fail "the second holder did not start"
}
release_second() { rm -f "$WORK/second.keep"; wait "$SECOND" 2>/dev/null || true; }
timer_wait() { sed -i "s/^ilock_timer_wait=.*/ilock_timer_wait=$1/" "$S/lib/ilock.sh"; }   # a short stand-in for the 1800 s

echo "-- hs mac: only an instance that still has to be pinned is locked"
fresh
mac
check_eq "all free: exit 0" 0 "$rc"
check "all three pinned, each under its lock and through ict" all_under_lock
check_eq "three pins" 3 "$(grep -c . "$LOCKS")"
check "the locks are free afterwards" instances_free
fresh; : > "$WORK/pinned/db"; : > "$WORK/pinned/web"; : > "$WORK/nomac/zed"
rm -rf "$HS_ILOCK_DIR"
mac
check_eq "nothing to pin: exit 0" 0 "$rc"
check "and no lock is taken" test ! -e "$HS_ILOCK_DIR"
fresh; : > "$WORK/pinned/web"; : > "$WORK/nomac/zed"
hold hold_instance web
mac web
check_eq "a pinned instance that is busy: exit 0" 0 "$rc"
check_match "and read as before" 'web: 00:16:3e:00:00:01 \(already pinned\)' "$out"
release_instance
hold hold_instance zed
mac zed
check_eq "one without a MAC that is busy: exit 0" 0 "$rc"
check_match "and skipped as before" 'zed: no MAC yet' "$out"
release_instance

echo "-- it is read again under the lock"
fresh; : > "$WORK/race/web"
mac web
check_eq "pinned by another command after the first look: exit 0" 0 "$rc"
check "read twice" test "$(grep -c '^config device get web eth0 hwaddr$' "$LOG")" = 2
check "nothing is pinned a second time" no_changes
check_match "and it is said" 'web: .* \(already pinned\)' "$out"

echo "-- hs mac and another holder exclude each other, a job and an install that waits (JR12, JR24)"
for holder in hold_instance hold_recipe; do
  fresh; hold "$holder" web
  HS_CALLER=ui mac web
  check_busy "mac web: refused beside $holder"
  check "mac web ($holder): nothing is changed" no_changes
  release_instance
  mac web
  check_eq "mac web ($holder): runs when the instance is free" 0 "$rc"
  check "mac web ($holder): pinned under the lock" pinned web
done

echo "-- one busy instance does not stop the others"
fresh; hold hold_instance web
start=$SECONDS
mac
check_eq "a person: exit 1" 1 "$rc"
check "at once" test $((SECONDS - start)) -le 5
check_match "one failure line names the busy one and its holder" "✗ $HOLDER_BUSY" "$out"
check "no machine lines" test -z "$(grep -E '^(status|code)	' <<<"$out")"
check "db is pinned" pinned db
check "zed, after the busy one, is pinned too" pinned zed
check "the busy one is not touched" untouched web
check_match "the hint for the new ones is still there" 'fixed IP' "$out"
hold_second zed
fresh
HS_CALLER=ui mac
check_eq "two busy: exit 1" 1 "$rc"
check_match "the reason names the first" "^reason	.*$HOLDER_BUSY" "$out"
check_match "and the second" "^reason	.*'zed' is being changed by " "$out"
check_match "with the code" '^code	instance\.busy$' "$out"
check "the free one is pinned" pinned db
release_second
release_instance

echo "-- all instances held (hs update, hs rebuild): the reason is said once, not once for each instance"
fresh
: > "$WORK/all.keep"; rm -f "$WORK/all.ready"
timeout 60 bash -c '. "$1/lib/ilock.sh"; ilock_what="update.sh"; ilock_all_hold; : >"$2/all.ready"
  for _ in {1..500}; do [ -e "$2/all.keep" ] || break; sleep 0.1; done' holder.sh "$S" "$WORK" >/dev/null 2>&1 &
ALLHOLDER=$!
for _i in {1..100}; do [ ! -e "$WORK/all.ready" ] || break; sleep 0.1; done
mac
check_eq "a person: exit 1" 1 "$rc"
check_eq "the line names the holder once" 1 "$(grep -o 'all instances are being changed by' <<<"$out" | grep -c .)"
check_match "and who it is" 'all instances are being changed by update\.sh' "$out"
check "nothing is changed" no_changes
fresh
HS_CALLER=ui mac
check_eq "the reason of the web too: once" 1 "$(grep -o 'all instances are being changed by' <<<"$out" | grep -c .)"
rm -f "$WORK/all.keep"; wait "$ALLHOLDER" 2>/dev/null || true

echo "-- a caller that holds the instance: nothing is taken again"
fresh
run_ bash "$S/lib/ilock.sh" hold web -- bash "$S/mac.sh" web db
check_eq "inherited: exit 0" 0 "$rc"
check "both pinned under a lock" all_under_lock
fresh; hold hold_instance web
timer_wait 20
start=$SECONDS
HS_CALLER=timer run_ bash "$S/lib/ilock.sh" hold db -- bash "$S/mac.sh" db web
check_eq "a timer that holds one: refused for the busy other" 1 "$rc"
check "without waiting for it while it holds a lock (JR31)" test $((SECONDS - start)) -le 8
check "its own is pinned" pinned db
release_instance

echo "-- the nightly run: one limit for the whole run"
check "the real limit is 30 minutes" grep -qx 'ilock_timer_wait=1800' "$SCRIPTS/lib/ilock.sh"
timer_wait 8
fresh; hold hold_instance web; hold_second zed
start=$SECONDS
HS_CALLER=timer mac
took=$((SECONDS - start))
check_eq "two stay busy: exit 1" 1 "$rc"
check "it waited the limit" test "$took" -ge 7
check "one limit for both, not one for each" test "$took" -le 13
check_match "names the first" "^reason	.*$HOLDER_BUSY" "$out"
check_match "and the second" "^reason	.*'zed' is being changed by " "$out"
check "the free one is pinned" pinned db
release_second
release_instance
timer_wait 40
fresh; hold hold_instance web
{ sleep 3; rm -f "$WORK/holder.keep"; } &
freer=$!
HS_CALLER=timer mac
wait "$freer"
check_eq "freed in time: exit 0" 0 "$rc"
check "and then pinned" pinned web
check "the others too" pinned zed
release_instance
fresh; hold hold_instance web; : > "$HS_LOCK_ADMIN"
start=$SECONDS
HS_CALLER=timer mac
check_eq "a pool change and a busy one: exit 0" 0 "$rc"
check "at once" test $((SECONDS - start)) -le 5
check_match "the skip is said" 'web: a pool change is running' "$out"
check "no refusal" test -z "$(grep -E '^(status|code)	' <<<"$out")"
check "the free ones are pinned" pinned zed
check "the busy one is not touched" untouched web
release_instance
rm -f "$HS_LOCK_ADMIN"
timer_wait 1800

echo "-- web: Pin MACs with one instance busy (hs sys admin start pin-macs)"
fresh; hold hold_instance web
run_ bash "$S/admin-change.sh" start pin-macs
check_eq "exit 1" 1 "$rc"
check_match "a failed pin" '^code	admin\.pin-failed$' "$out"
check_match "that names the busy instance and the change that holds it" "^reason	$HOLDER_BUSY\$" "$out"
check_eq "four machine lines or fewer, one reason" 1 "$(grep -c '^reason	' <<<"$out")"
check "the others are pinned" pinned zed
release_instance
fresh
run_ bash "$S/admin-change.sh" start pin-macs
check_eq "free: done" "0 status	done" "$rc $out"

echo "-- create-share --ct and another holder exclude each other (JR12, JR24)"
echo zfs > "$HS_BULK_TYPE_FILE"
for holder in hold_instance hold_recipe; do
  fresh; hold "$holder" app
  : > "$LOG"   # the holding recipe asked Incus while it started
  HS_CALLER=job share newshare --ct app /data
  check_busy "create-share --ct app: refused beside $holder"
  check "($holder): before the first question to Incus and the first zfs, chown and chmod" no_calls
  check "($holder): no folder is made" test ! -e "$HS_BULK/shares/newshare"
  check "($holder): and the ledger of created things is untouched" test -z "$(grep -r newshare "$HS_STATE_DIR" 2>/dev/null)"
  rc=0
  share newshare --ct app /data
  check_eq "($holder): a person is refused" 1 "$rc"
  check_match "($holder): with one failure line" "✗ $HOLDER_BUSY" "$out"
  release_instance
  rc=0
  share newshare --ct app /data
  check_eq "($holder): runs when the instance is free" 0 "$rc"
  check "($holder): changes under the lock, through ict" all_under_lock
  check "($holder): the lock is free after the run" instances_free
  rm -rf "$HS_BULK/shares/newshare"
done

echo "-- every change of create-share goes through ict, under the lock"
# row: layout | arguments after the name | changes
for row in "zfs|--ct app /data --as 1000:1000|2" "zfs|--ct app /data|1" "snapraid|--ct app /data|2" \
           "zfs|--sensitive --ct app /data|1" "snapraid|--sensitive --ct app /data|1"; do
  IFS='|' read -r layout args count <<<"$row"
  read -r -a argv <<<"$args"
  echo "$layout" > "$HS_BULK_TYPE_FILE"
  fresh
  share "s$count${layout}${#argv[@]}" "${argv[@]}"
  check_eq "$layout $args: exit 0" 0 "$rc"
  check_eq "$layout $args: $count changes" "$count" "$(grep -c . "$LOCKS")"
  check "$layout $args: each under the lock and through ict" all_under_lock
  fresh
  run_ bash "$S/lib/ilock.sh" hold app -- bash "$S/create-share.sh" "i$count${layout}${#argv[@]}" "${argv[@]}"
  check_eq "$layout $args: runs under the lock of its caller" 0 "$rc"
  check "$layout $args: and changes under it" all_under_lock
done
echo zfs > "$HS_BULK_TYPE_FILE"

echo "-- without --ct nothing is locked"
fresh; rm -rf "$HS_ILOCK_DIR"
share plain
check_eq "exit 0" 0 "$rc"
check "no lock folder is made" test ! -e "$HS_ILOCK_DIR"
fresh; hold hold_instance app
share plain2
check_eq "and a held instance is no obstacle" 0 "$rc"
release_instance

echo "-- words that name no instance"
fresh
share nothing --ct nope /data
check_match "one that does not exist is answered as before" "'nope' does not exist\." "$out"
fresh; rc=0
HS_CALLER=job share nothing --ct local:app /data
check_match "one that Incus answers but that cannot be locked is refused" '^code	name\.invalid$' "$out"
check "and nothing is made or changed" test ! -e "$HS_BULK/shares/nothing" -a ! -s "$LOCKS"

echo "-- web: add a share that is mounted into a held instance (hs sys shares start, ADR 0038 N3)"
add() { run_ bash "$S/share-change.sh" "$@"; }
no_job() { ! grep -q '^systemd-run ' "$LOG"; }
fresh; hold hold_instance app
add plan webshare add --kind shares --ct app --path /data
check_eq "the plan still works" 0 "$rc"
rc=0
add start webshare add --kind shares --ct app --path /data
check_busy "start: refused"
check "and no job is started" no_job
fresh
add start webshare add --kind shares
check_match "an add without an instance starts" '^status	started' "$out"
release_instance
fresh
add start webshare add --kind shares --ct app --path /data
check_match "free: the job starts" '^status	started' "$out"
check "the request keeps no lock" instances_free

finish

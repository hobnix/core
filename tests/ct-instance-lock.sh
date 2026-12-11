#!/usr/bin/env bash
# hs ct and the instance lock (#1339, ADR 0038 JR24 and JR37): every changing subcommand of scripts/manage-ct.sh and an install that waits
# at a question exclude each other, as do it and any other holder; reads and dry runs take nothing; `ct-change.sh start` refuses a held
# instance before it starts a job; the job of a create holds the new name from the create to the last bind; update-all fails the busy one only.
# Real flock (Linux only). The scripts run from a copy whose mac.sh, unifi.sh and create-share.sh only write down what they were asked and
# whether the instance is locked then (the last case puts the real mac.sh and create-share.sh back). A fake incus does the same.
# No root, no Incus.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! real_flock; then skip "no flock or no /proc/self/fdinfo (Linux only): ct-instance-lock not run"; finish; exit $?; fi
have jq || { skip "the instance lock tests of hs ct need jq"; finish; exit $?; }

export HS_LANG=en HS_PLAIN=1 HS_CALLER=test HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings HS_ETC_DIR=$WORK/etc HS_MACHINE_FILE=$WORK/machine.toml
export HS_JOBS_DIR=$WORK/jobs HS_JOB_NOBUMP=1 HS_JOB_RECORD=python HS_AUDIT_OFF=1
unset HS_ILOCK_HELD HS_JOB_ID HS_JOB_UNIT HS_JOB_PID HS_OWNER HS_MANAGE_CT HS_CT_UPDATE_ALL HS_CT_BINDINGS HS_CT_POOLS HS_GUIDED_TTY
BIN=$WORK/bin; S=$WORK/repo/scripts
export LOG=$WORK/calls.log LOCKS=$WORK/locks.log WORK
mkdir -p "$BIN" "$HS_STATE_DIR" "$HS_SETTINGS_DIR" "$HS_ETC_DIR" "$HS_JOBS_DIR" "$WORK/repo"
cp -r "$SCRIPTS" "$S"
printf 'pools = { ssd = { role = "apps", kind = "zfs" } }\n' > "$HS_MACHINE_FILE"

# is the instance locked now
cat > "$BIN/state-of" <<'FAKE'
#!/usr/bin/env bash
if [ -e "$HS_ILOCK_DIR/instance/$1" ] && ! flock -n -x "$HS_ILOCK_DIR/instance/$1" true; then echo locked; else echo free; fi
FAKE
# every call is written down; for a change also whether the instance under test ($TARGET) is locked at that moment
fake_incus "$BIN/incus" <<'FAKE'
echo "$*" >> "$LOG"
t=${TARGET:-web}
case "$*" in
  "init "*|"start "*|"stop "*|"restart "*|"delete "*|"snapshot create "*|"snapshot delete "*|"snapshot restore "*|"config set "*| \
  "config unset "*|"config device add "*|"config device remove "*|"config device set "*|"config device override "*| \
  "storage volume create "*|"storage volume attach "*|"exec $t -- update")
    echo "$t $(state-of "$t") :: $*" >> "$LOCKS"
    [ "${HS_ILOCK_VIA:-}" != 1 ] || echo "$*" >> "$WORK/via-ict.log" ;;
esac
case "$*" in
  "info new"|"info Bad_Name") exit 1 ;;
  "query /1.0/instances/"*"/snapshots?recursion=1") echo '[{"name":"s1","created_at":"2026-01-01T00:00:00Z"},{"name":"s2","created_at":"2026-01-02T00:00:00Z"}]' ;;
  "query /1.0/instances/"*)
    owner=; [ ! -e "$WORK/owner" ] || owner=docker
    echo "{\"type\":\"container\",\"config\":{\"user.hs.managed_by\":\"$owner\"},\"expanded_devices\":{\"eth0\":{\"type\":\"nic\",\"hwaddr\":\"aa:bb:cc:dd:ee:ff\"}}}" ;;
  "snapshot restore "*) rm -f "$WORK/owner" ;;   # the snapshot is older than the owner's mark
  "config get "*" raw.idmap") cat "$WORK/idmap" 2>/dev/null || true ;;
  "config get "*" volatile.eth0.hwaddr") echo 00:16:3e:00:00:09 ;;
  "config device get "*|"storage volume show "*) exit 1 ;;
  "list -f csv -c n,s,t") printf 'db,RUNNING,CONTAINER\nweb,RUNNING,CONTAINER\n' ;;
  # what the core path of start and stop reads (HOBNIX_BIN, #1342)
  "list -f json") echo '[{"name":"db","type":"container","status":"Running","expanded_devices":{}},{"name":"web","type":"container","status":"Running","expanded_devices":{}}]' ;;
  list*|"profile list "*) echo '[]' ;;
esac
exit 0
FAKE
# the log's path is written in: hobnix starts systemd-run with a cleared environment
printf '#!/usr/bin/env bash\necho "systemd-run $*" >> %q\n' "$LOG" > "$BIN/systemd-run"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/systemctl"
# the children of manage-ct.sh that change an instance; they write down the state the instance is in while they run
for child in mac unifi create-share; do
  cat > "$S/$child.sh" <<'STUB'
case "$*" in *--dry-run*) echo "  would run ${0##*/}"; exit 0 ;; esac
echo "${TARGET:-web} $(state-of "${TARGET:-web}") :: child ${0##*/} $*" >> "$LOCKS"
[ "${0##*/}" != create-share.sh ] || echo changed > "$WORK/idmap"
STUB
done
printf 'exit 0\n' > "$S/live.sh"
printf 'event_emit() { return 0; }\n' > "$S/lib/event.sh"
chmod +x "$BIN"/*
export PATH="$BIN:$PATH" HS_INCUS=$BIN/incus HS_SYSTEMCTL=$BIN/systemctl

fresh() { : > "$LOG"; : > "$LOCKS"; rm -f "$WORK/idmap" "$WORK/owner"; rc=0; }
ct() { fresh; out=$(timeout 60 bash "$S/manage-ct.sh" "$@" </dev/null 2>&1) || rc=$?; }
change() { fresh; out=$(timeout 60 bash "$S/ct-change.sh" "$@" </dev/null 2>&1) || rc=$?; }
same_minute() { sed -E 's/before-update-[0-9]{8}-[0-9]{4}/before-update-TIME/g'; }   # two plans may fall into two minutes
dry() { timeout 60 bash "$S/manage-ct.sh" "$@" --dry-run </dev/null 2>&1 | same_minute; }
no_changes() { [ ! -s "$LOCKS" ]; }
no_calls() { [ ! -s "$LOG" ]; }
all_under_lock() { [ -s "$LOCKS" ] && ! grep -q ' free :: ' "$LOCKS"; }
no_job() { ! grep -q '^systemd-run ' "$LOG"; }
# hold <holder function> <instance>: HOLDER_BUSY is the refusal that names it
hold() {
  "$1" "$2"
  [ "$1" != hold_instance ] || HOLDER_BUSY=${HOLDER_BUSY_JOB/\'web\'/\'$2\'}
}

# every changing subcommand: instance | a line the log of its changes must hold | arguments
SUBCOMMANDS=(
  "new|start new|--create new"
  "new|child mac.sh new|--create new --vm --disk 30"
  "new|config device add new install disk|--create new --vm --iso $WORK/x.iso"
  "new|restart new|--create new --ip 10.0.0.9"
  "web|snapshot create web s9|web --snapshot s9"
  "web|snapshot restore web s1|web --restore s1"
  "web|snapshot delete web s1|web --delete-snapshot s1"
  "web|exec web -- update|web --update"
  "web|storage volume attach default data web|web --add-storage fast data /data"
  "web|config device set web data readonly=true|web --add-storage fast data /data --readonly"
  "web|restart web|web --add-storage shares media /media --as 1000:1000"
  "web|config device remove web data|web --remove-storage data"
  "web|config set web limits.memory=1024MiB|web --set ram=1024 cpu=2 disk=20 autostart=on docker=yes"
  "web|config unset web limits.memory|web --set ram=none cpu=none autostart=off docker=no"
  "web|restart web|web --set ip=10.0.0.9"
  "web|config set web boot.autostart=true|web --autostart on --hs-words"
  "web|start web|web --start"
  "web|stop web|web --stop"
  "web|config unset web boot.autostart|web --stop --keep-off"
  "web|restart web|web --restart"
  "web|delete -f web|web --delete --yes"
)
touch "$WORK/x.iso"

echo "-- each changing subcommand and another holder exclude each other, a job and an install that waits (JR12, JR24)"
for row in "${SUBCOMMANDS[@]}"; do
  IFS='|' read -r inst want args <<<"$row"
  read -r -a argv <<<"$args"
  export TARGET=$inst
  free_plan=$(dry "${argv[@]}")
  for holder in hold_instance hold_recipe; do
    hold "$holder" "$inst"
    ct "${argv[@]}"
    check_busy "$args: refused beside $holder"
    check "$args ($holder): before the first question to Incus" no_calls
    check "$args ($holder): and nothing is changed" no_changes
    release_instance
  done
  hold hold_instance "$inst"
  fresh
  held_plan=$(dry "${argv[@]}")
  check_eq "$args: the dry run of a held instance is byte for byte the free one" "$free_plan" "$held_plan"
  check "$args: and changes nothing" no_changes
  release_instance
  ct "${argv[@]}"
  check_eq "$args: runs when the instance is free" 0 "$rc"
  check "$args: makes its change" grep -qF ":: $want" "$LOCKS"
  check "$args: every change and child runs under the lock" all_under_lock
  check "$args: the lock is free after the run" instances_free
  # a caller that holds the instance (hs docker, a recipe, the app update): nothing is taken again and nothing is refused
  fresh
  out=$(timeout 60 bash "$S/lib/ilock.sh" hold "$inst" -- bash "$S/manage-ct.sh" "${argv[@]}" </dev/null 2>&1) || rc=$?
  check_eq "$args: runs under the lock of its caller" 0 "$rc"
  check "$args: and changes under it" all_under_lock
done
export TARGET=web
check_match "the dry run names incus, not the helper" '^  incus start web$' "$(dry web --start)"
check "no dry run line names the helper" test -z "$(for row in "${SUBCOMMANDS[@]}"; do read -r -a argv <<<"${row##*|}"; dry "${argv[@]}"; done | grep -w ict)"

echo "-- all instances held by the caller (a package bundle, a blueprint)"
fresh
out=$(timeout 60 bash -c '. "$1/lib/ilock.sh"; ilock_all_hold; bash "$1/manage-ct.sh" web --restart' _ "$S" </dev/null 2>&1) || rc=$?
check_eq "nothing more is taken" 0 "$rc"
check "and the restart runs (ict lets it pass under the lock over all)" grep -qx 'restart web' "$LOG"

echo "-- a restore that puts the owner back changes under the lock too"
fresh; : > "$WORK/owner"
out=$(timeout 60 bash "$S/manage-ct.sh" web --restore s1 </dev/null 2>&1) || rc=$?
check "the mark of the owner is set again" grep -qx 'web locked :: config set web user.hs.managed_by=docker' "$LOCKS"
check "all under the lock" all_under_lock

echo "-- a person at a terminal reads one failure line that names the job"
hold hold_instance web
fresh
out=$(env -u HS_CALLER timeout 60 bash "$S/manage-ct.sh" web --stop </dev/null 2>&1) || rc=$?
check_eq "refused" 1 "$rc"
check_match "the line" "✗ $HOLDER_BUSY" "$out"
check "no machine lines" test -z "$(grep -E '^(status|code)	' <<<"$out")"

echo "-- reads take nothing"
for args in "--list" "--profiles" "web --storage" "web --users" "web --snapshots"; do
  read -r -a argv <<<"$args"
  ct "${argv[@]}"
  check_eq "$args: beside a holder" 0 "$rc"
done
release_instance

echo "-- words that name no instance"
ct Bad_Name --start
check_match "one that does not exist is answered as before" "'Bad_Name' does not exist\." "$out"
ct local:web --start
check_match "one that Incus answers but that cannot be locked is refused" "code	name\.invalid" "$out"
check "and nothing is changed" no_changes

echo "-- delete takes the lock before it asks for the name"
fresh
: > "$WORK/delete.out"
{
  for _ in {1..100}; do ! grep -q "are deleted for good" "$WORK/delete.out" || break; sleep 0.1; done
  state-of web > "$WORK/asked"
  echo web
} | timeout 60 bash "$S/manage-ct.sh" web --delete >"$WORK/delete.out" 2>&1 || rc=$?
check_eq "locked while the question is open" locked "$(cat "$WORK/asked")"
check_eq "and deleted after the name" 0 "$rc"
check "under the lock" all_under_lock
hold hold_instance web
fresh
out=$(echo web | timeout 60 bash "$S/manage-ct.sh" web --delete 2>&1) || rc=$?
check_busy "a busy instance is refused"
check "before the warning and the question" test -z "$(grep 'deleted for good' <<<"$out")"
release_instance

echo "-- ct-change.sh: start refuses a held instance before it starts a job, plan does not (ADR 0038 N3)"
WEB=(
  "start" "stop" "restart" "snapshot" "restore --snapshot s1" "delete-snapshot --snapshot s1" "add-storage --kind fast --name data --path /data"
  "remove-storage --device data" "set --ram 1024" "ip --address 10.0.0.9" "update" "delete"
)
for row in "${WEB[@]}" "create"; do
  read -r -a argv <<<"$row"
  inst=web; [ "$row" != create ] || inst=new
  export TARGET=$inst
  change plan "$inst" "${argv[@]}"; free_plan=$(same_minute <<<"$out")
  hold hold_instance "$inst"
  change plan "$inst" "${argv[@]}"
  check_eq "plan $row: a held instance still has its plan" "0 $free_plan" "$rc $(same_minute <<<"$out")"
  change start "$inst" "${argv[@]}" --confirm "$inst"
  check_busy "start $row: refused"
  check "start $row: no job" no_job
  release_instance
  change start "$inst" "${argv[@]}" --confirm "$inst"
  check_match "start $row: free, the job starts" '^status	started' "$out"
  check "start $row: the request keeps no lock" instances_free
done
export TARGET=web
echo "-- hs ct <ct> update as a background job from a terminal: the request is refused like one from the web (ADR 0038 N3)"
job_from_terminal() {   # a person answers yes to "run it as a job?"
  fresh
  out=$(echo y | env -u HS_CALLER HS_FORCE_TTY=1 timeout 60 bash "$S/lib/hs.sh" ct web update 2>&1) || rc=$?
}
hold hold_instance web
job_from_terminal
check_eq "held: refused" 1 "$rc"
check_match "one failure line that names the job in the way" "✗ $HOLDER_BUSY" "$out"
check "no job" no_job
release_instance
job_from_terminal
check_eq "free: the request is taken" 0 "$rc"
check "the job starts" grep -q '^systemd-run .*hs ct web update' "$LOG"
check "the request keeps no lock" instances_free

hold hold_instance web
# update all as a background job from a terminal starts like the one from the web (JR37): yes to the update, yes to the job
fresh
out=$(printf 'y\ny\n' | env -u HS_CALLER HS_GUIDED_TTY=1 timeout 60 bash "$S/ct-update-all.sh" db web 2>&1) || rc=$?
check_eq "update all as a job from a terminal, one instance held: taken" 0 "$rc"
check "its job starts" grep -q '^systemd-run .*--unit=hs-job-ct-update-all-' "$LOG"
check "with the held one in its list" grep -q 'ct-update-all\.sh --yes db web$' "$LOG"   # the end of the command, lines below the call
check "the request changes nothing" no_changes
# while it is held, its holder makes a snapshot: the list of web is longer from the second look on
mv "$BIN/incus" "$BIN/incus.plain"
fake_incus "$BIN/incus" <<'FAKE'
if [ "$1 $2 $3" = "snapshot list web" ]; then
  echo "$*" >> "$LOG"
  [ ! -e "$WORK/looked" ] || echo web/made-by-the-holder
  : > "$WORK/looked"; exit 0
fi
if [ "$1 $2 $3" = "snapshot list db" ]; then
  echo "$*" >> "$LOG"
  ! grep -q '^snapshot create db ' "$LOG" || echo db/made-by-this-run
  exit 0
fi
exec "${0%/*}/incus.plain" "$@"
FAKE
chmod +x "$BIN/incus"
change start all update-all
check_match "update-all starts also when one of its instances is busy" '^status	started' "$out"
fresh
out=$(HS_CALLER=job timeout 60 bash "$S/ct-update-all.sh" --yes db web </dev/null 2>&1) || rc=$?
check_eq "its job fails" 1 "$rc"
check_match "the busy one names the job in the way" "$HOLDER_BUSY_JOB" "$out"
check "and is not touched" test -z "$(grep -E '^(snapshot create web|exec web -- (update|sh -c apt))' "$LOG")"
check "the other one is updated" grep -qx 'exec db -- update' "$LOG"
check_match "one of two failed" '1 of 2' "$out"
check_match "the result says that this run made no snapshot of the busy one, and names the holder" \
  "web: this run made no snapshot and changed nothing\. $HOLDER_BUSY_JOB" "$out"
check "a snapshot of the holder is not listed as one of this run" test -z "$(grep -E 'made-by-the-holder|restore' <<<"$(grep -w web <<<"$out")")"
check_match "the updated one still shows its own" 'db +ok +made-by-this-run' "$out"
release_instance
mv "$BIN/incus.plain" "$BIN/incus"

echo "-- apply-create holds the new name from before the create to the last bind"
export TARGET=new GAPS=$WORK/gaps
cat > "$WORK/manage-between" <<'WRAP'
state-of new >> "$GAPS"
bash "$WORK/repo/scripts/manage-ct.sh" "$@" || exit 1
state-of new >> "$GAPS"
WRAP
chmod +x "$WORK/manage-between"
# the runs after the create ask Incus about the instance, which exists by then
mv "$BIN/incus" "$BIN/incus.fake"
fake_incus "$BIN/incus" <<'FAKE'
[ "$1" != init ] || : > "$WORK/created"
if [ "$*" = "info new" ] && [ -e "$WORK/created" ]; then echo "$*" >> "$LOG"; exit 0; fi
exec "${0%/*}/incus.fake" "$@"
FAKE
chmod +x "$BIN/incus"
fresh; : > "$GAPS"; rm -f "$WORK/created"
out=$(HS_MANAGE_CT=$WORK/manage-between timeout 60 bash "$S/ct-change.sh" apply-create --create new --bind fast:data:/data --bind fast:more:/more </dev/null 2>&1) || rc=$?
check_eq "created and bound" 0 "$rc"
check_eq "locked before, between and after the three runs" "6 locked" "$(sort "$GAPS" | uniq -c | awk '{ printf "%s %s", $1, $2 }')"
check "both binds under the lock" test "$(grep -c '^new locked :: storage volume attach ' "$LOCKS")" = 2
check "all under the lock" all_under_lock
check "free after the job" instances_free
hold hold_instance new
fresh; rm -f "$WORK/created"
out=$(timeout 60 bash "$S/ct-change.sh" apply-create --create new --bind fast:data:/data </dev/null 2>&1) || rc=$?
check_busy "apply-create of a held name is refused"
check "before anything" no_calls
release_instance

echo "-- the real mac.sh and create-share.sh inherit the lock of hs ct and change under it (JR38)"
cp "$SCRIPTS/mac.sh" "$SCRIPTS/create-share.sh" "$S/"
printf '#!/usr/bin/env bash\nexit 0\n' > "$S/sync-shares.sh"
for c in zfs chown chmod net; do printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/$c"; /usr/bin/chmod +x "$BIN/$c"; done
printf 'pools = { tank = { role = "data", kind = "zfs" }, ssd = { role = "apps", kind = "zfs" } }\n' > "$HS_MACHINE_FILE"
export HS_POOLS_ROOT=$WORK/pools HS_LIVE_LOG=$WORK/live.log
mv "$BIN/incus.fake" "$BIN/incus"
export TARGET=web
: > "$WORK/via-ict.log"
ct web --add-storage shares media /media --as 1000:1000
check_eq "storage add of a share: exit 0" 0 "$rc"
check "create-share.sh maps the user under the lock" grep -qx 'web locked :: config set web raw.idmap -' "$LOCKS"
check "and adds the device under it" grep -q '^web locked :: config device add web media disk ' "$LOCKS"
check "both through ict" test "$(grep -cE '^config (set web raw\.idmap -$|device add web media disk )' "$WORK/via-ict.log")" = 2
check "all under the lock" all_under_lock
check "free afterwards" instances_free
export TARGET=new
ct --create new --vm --disk 30
check_eq "create of a VM: exit 0" 0 "$rc"
check "mac.sh pins under the lock" grep -qx 'new locked :: config device override new eth0 hwaddr=00:16:3e:00:00:09' "$LOCKS"
check "through ict" grep -qx 'config device override new eth0 hwaddr=00:16:3e:00:00:09' "$WORK/via-ict.log"
check "all under the lock" all_under_lock
check "free afterwards" instances_free

finish

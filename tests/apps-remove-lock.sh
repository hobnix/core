#!/usr/bin/env bash
# Remove an app and clean up after a failed install, with the locks (#1339, ADR 0038 JR40): scripts/apps-remove.sh and scripts/apps-recover.sh
# take the storage lock (when a share on a data pool goes) and then the lock of every instance they change, before their first line: the
# instance of the app, and with --delete-data the instances that mount a share that goes. An instance that another command holds refuses the
# run with nothing changed; a request from the web (start) is refused before a job exists and keeps no lock. What the run changes in an
# instance goes through ict. Real flock (Linux only), stand-ins for Incus, Samba, the services and share-delete: no root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! real_flock; then skip "no flock or no /proc/self/fdinfo (Linux only): apps-remove-lock not run"; finish; exit $?; fi
have jq || { skip "the lock tests of app removal need jq"; finish; exit $?; }

export HS_LANG=en HS_PLAIN=1 HS_STATE_DIR=$WORK/state HS_JOBS_DIR=$WORK/jobs HS_BULK=$WORK/bulk HS_FAST=$WORK/fast HS_BULK_TYPE_FILE=$WORK/bulk-type
export HS_MACHINE_FILE=$WORK/no-machine.toml HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_LIVE_LOG=$WORK/live.log HS_AUDIT_OFF=1
export HS_SERVICES_DIR=$WORK/services.d HS_JOB_RECORD=python
unset HS_CALLER HS_GUIDED_TTY HS_ILOCK_HELD HS_BULK_HELD HS_JOB_ID HS_JOB_UNIT HS_JOB_PID HS_OWNER
BIN=$WORK/bin
export CHANGES=$WORK/changes.log JOBLOG=$WORK/job.log WORK PHOTOS=$HS_BULK/shares/photos   # PHOTOS: the folder of the share photos
mkdir -p "$BIN" "$HS_STATE_DIR" "$HS_JOBS_DIR" "$HS_SERVICES_DIR" "$HS_BULK/shares" "$HS_FAST" "$WORK/jl" "$WORK/mounts" "$WORK/ct"

# the state of an instance lock, and of the storage lock, as an outsider sees them
cat > "$BIN/state-of" <<'FAKE'
#!/usr/bin/env bash
if [ -e "$HS_ILOCK_DIR/instance/$1" ] && ! flock -n -x "$HS_ILOCK_DIR/instance/$1" true; then echo locked; else echo free; fi
FAKE
cat > "$BIN/storage-of" <<'FAKE'
#!/usr/bin/env bash
if flock -n "$HS_LOCK" true; then echo free; else echo held; fi
FAKE
# $WORK/ct/<name>: the instance exists. $WORK/list-first.json and list-late.json: what `list` answers the first time and then.
# Every change is written down with the lock state of the instance, whether it came through ict (HS_ILOCK_VIA) and the storage lock.
cat > "$BIN/incus" <<'FAKE'
#!/usr/bin/env bash
case "$*" in
  "info "*) n=$(cat "$WORK/unknown/$2" 2>/dev/null || echo 0)   # $WORK/unknown/<name>: so many looks cannot tell (Incus unreachable)
            if [ "$n" -gt 0 ]; then echo $((n - 1)) > "$WORK/unknown/$2"; exit 2; fi
            [ -e "$WORK/ct/$2" ] ;;
  "config get "*" user.hs.managed_by") exit 0 ;;
  "list -f json") if [ -e "$WORK/listed" ]; then cat "$WORK/list-late.json"; else : > "$WORK/listed"; cat "$WORK/list-first.json"; fi ;;
  "delete -f "*) echo "incus $* $(state-of "$3") via=${HS_ILOCK_VIA:-0} storage=$(storage-of)" >> "$CHANGES"; rm -f "$WORK/ct/$3" ;;
  "storage volume delete "*) echo "incus $* free via=${HS_ILOCK_VIA:-0} storage=$(storage-of)" >> "$CHANGES" ;;
  *) exit 1 ;;
esac
FAKE
# Samba knows the share photos (with $WORK/net-late: not at the first look, only from the second on)
cat > "$BIN/net" <<'FAKE'
#!/usr/bin/env bash
if [ -e "$WORK/net-late" ]; then rm -f "$WORK/net-late"; exit 0; fi
[ "$*" = "conf getparm photos path" ] && echo "$PHOTOS"
exit 0
FAKE
# share-delete.sh: the storage lock and the lock of every instance that mounts the share, as they are while it runs
cat > "$WORK/share-delete.sh" <<'FAKE'
#!/usr/bin/env bash
line="share $1 storage=$(storage-of)"
for m in $(cat "$WORK/mounts/$1" 2>/dev/null); do line+=" $m=$(state-of "$m")"; done
echo "$line" >> "$CHANGES"
mv "$PHOTOS" "$PHOTOS.deleted"
FAKE
printf '#!/usr/bin/env bash\necho "service $2" >> "$CHANGES"\nrm -f "$HS_SERVICES_DIR/$2.toml"\n' > "$WORK/services.sh"
printf '#!/usr/bin/env bash\nexit 0\n' > "$WORK/unifi.sh"
cat > "$WORK/jl/job.sh" <<'FAKE'
hs_job() { echo "hs_job $*" >> "$JOBLOG"; echo hs-job-test; }
hs_job_record() { echo "20260101-000000-demo-abcd"; }
FAKE
/usr/bin/chmod +x "$BIN"/* "$WORK/share-delete.sh" "$WORK/services.sh" "$WORK/unifi.sh"
export PATH="$BIN:$PATH" HS_INCUS=$BIN/incus HS_NET=$BIN/net HS_SHARE_DELETE=$WORK/share-delete.sh HS_SERVICES=$WORK/services.sh HS_UNIFI=$WORK/unifi.sh HS_JOB_LIB=$WORK/jl/job.sh
export HS_ORCHESTRATE=/bin/true

# the app "app": its instance, its service, a share on the data pool; "other" mounts the share (or "late", after the second look)
ledger() { echo "$HS_STATE_DIR/apps/app.toml"; }
fresh() {   # fresh [mounted by]
  : > "$CHANGES"; : > "$JOBLOG"; rm -rf "$HS_STATE_DIR/apps" "$WORK/ct" "$HS_BULK/shares" "$HS_FAST/shares" "$WORK/listed" "$WORK/mounts" "$WORK/unknown" "$WORK/net-late"
  mkdir -p "$WORK/ct" "$WORK/mounts" "$WORK/unknown" "$PHOTOS"
  touch "$WORK/ct/app" "$WORK/ct/other" "$WORK/ct/late"; : > "$HS_SERVICES_DIR/app.toml"; echo photo > "$PHOTOS/photo.jpg"
  CREATED_APP=app bash -c ". $SCRIPTS/lib/created.sh; created container app container; created service app; created share photos $PHOTOS"
  printf '%s\n' "${1:-other}" > "$WORK/mounts/photos"
  jq -n --arg p "$PHOTOS" '[{name:"app",devices:{}},{name:"late",devices:{}},{name:"other",devices:{photos:{type:"disk",source:$p,path:"/photos"}}}]' > "$WORK/list-first.json"
  cp "$WORK/list-first.json" "$WORK/list-late.json"
  [ "${1:-other}" != late ] || mounted_by late
}
mounted_by() {   # the second look finds the share mounted by <instance> as well
  jq -n --arg p "$PHOTOS" --arg n "$1" '[{name:"app",devices:{}},{name:"other",devices:{}},{name:$n,devices:{photos:{type:"disk",source:$p,path:"/photos"}}}]' > "$WORK/list-late.json"
  jq -n '[{name:"app",devices:{}},{name:"other",devices:{}},{name:"late",devices:{}}]' > "$WORK/list-first.json"
}
failed_job() {   # a failed install of "app": sets FJ
  FJ=$(python3 "$SCRIPTS/job-record.py" new --slug app-install-app --desc "hs apps install app" --unit u --source cli --initiator t)
  python3 "$SCRIPTS/job-record.py" run "$FJ"
  python3 "$SCRIPTS/job-record.py" result "$FJ" --json '{"status":"failed","failed_step":"run:configure","reason":"x","tail":"-","package":"app","repo":"-","tag":"v1","instance":"app"}'
  python3 "$SCRIPTS/job-record.py" finish "$FJ" 1
}
run_() { rc=0; out=$(timeout 60 "$@" </dev/null 2>&1) || rc=$?; }
# the run form as the job runs it (HS_JOB_ID: the refusal lines, not the one line for a person at a terminal)
JOB_ID=20260101-000000-app-remove-abcd
job_of() { if [ "$1" = run ]; then echo "$JOB_ID"; fi; }
rm_app() { HS_JOB_ID=$(job_of "$1") run_ bash "$SCRIPTS/apps-remove.sh" "$@"; }
recover() { HS_JOB_ID=$(job_of "$1") run_ bash "$SCRIPTS/apps-recover.sh" "$@"; }
at_terminal() { run_ bash "$SCRIPTS/$1" "${@:2}"; }   # the run form typed by a person: no job
one_line() {   # one_line <text>: the last command was refused with one failure line, no refusal lines
  [ "$rc" = 1 ] && grep -q "✗ .*$1" <<<"$out" && ! grep -q "^status	refused" <<<"$out" && ! grep -q "^code	" <<<"$out"
}
no_changes() { [ ! -s "$CHANGES" ]; }
all_via_ict() { grep -q '^incus ' "$CHANGES" && ! grep '^incus ' "$CHANGES" | grep -qv ' via=1 '; }
locks_free() { instances_free && flock -n "$HS_LOCK" true; }
sum_of() { cksum < "$(ledger)"; }
hold_with() {   # hold_with <instance>: another command holds it; HOLDER_BUSY names it
  hold_instance "$1"
  HOLDER_BUSY=${HOLDER_BUSY_JOB/\'web\'/\'$1\'}
}
hold_storage() {   # the storage lock is taken by a parity sync until release_storage (at most 50 s)
  rm -f "$WORK/storage.ready"; : > "$WORK/storage.keep"
  timeout 60 flock -x "$HS_LOCK" bash -c ': > "$1/storage.ready"; for _ in {1..500}; do [ -e "$1/storage.keep" ] || break; sleep 0.1; done' x "$WORK" >/dev/null 2>&1 &
  STORAGE=$!
  local _i
  for _i in {1..100}; do [ ! -e "$WORK/storage.ready" ] || return 0; sleep 0.1; done
  fail "the holder of the storage lock did not start"
}
release_storage() { rm -f "$WORK/storage.keep"; wait "$STORAGE" 2>/dev/null || true; }
trap 'release_storage 2>/dev/null; release_instance 2>/dev/null; cleanup' EXIT

echo "-- remove, the data kept: the instance of the app is locked"
fresh
hold_with app
rm_app run remove app
check_busy "the instance is held by another command: refused"
check "nothing was changed" no_changes
check "the instance, the description and the share are there" test -e "$WORK/ct/app" -a -e "$HS_SERVICES_DIR/app.toml" -a -d "$HS_BULK/shares/photos"
release_instance
fresh
sum=$(sum_of)
hold_with app
rm_app run remove app
check_busy "the same again: still refused, a second time"
check_eq "the ledger is as it was" "$sum" "$(sum_of)"
release_instance
rm_app run remove app
check_eq "free: exit 0" 0 "$rc"
check "the instance is deleted through ict, under its lock" grep -q '^incus delete -f app locked via=1 storage=free$' "$CHANGES"
check "every change of an instance came through ict" all_via_ict
check "the storage lock is not taken: the data is kept" test "$(grep -c 'storage=held' "$CHANGES")" = 0
check "the share was not touched" test -d "$HS_BULK/shares/photos"
check "the locks are free afterwards" locks_free

echo "-- remove with the data: the storage lock, then the instance and the instance that mounts the share"
fresh
hold_with other
rm_app run remove app --delete-data
check_busy "a second instance that mounts the share is held: refused"
check "before the first line: nothing was changed" no_changes
check "not the service, not the instance, not the share" test -e "$HS_SERVICES_DIR/app.toml" -a -e "$WORK/ct/app" -a -d "$HS_BULK/shares/photos"
release_instance
check "and no lock is kept" locks_free
fresh
rm_app run remove app --delete-data
check_eq "free: exit 0" 0 "$rc"
check_eq "share-delete ran under the storage lock and the lock of the instance that mounts the share" "share photos storage=held other=locked" "$(grep '^share ' "$CHANGES")"
check "the instance was deleted under its lock, through ict" grep -q '^incus delete -f app locked via=1 storage=held$' "$CHANGES"
check "every change of an instance came through ict" all_via_ict
check "the share was taken away" test ! -e "$HS_BULK/shares/photos" -a -f "$HS_BULK/shares/photos.deleted/photo.jpg"
check "the locks are free afterwards" locks_free

echo "-- a mount that appears after the first look is a late take"
fresh late
hold_with late
rm_app run remove app --delete-data
check_busy "busy at the second look: the plain refusal instance.busy (not the order refusal), naming the holder"
check "nothing was changed" no_changes
check "the list was read twice" test -e "$WORK/listed"
release_instance
check "and no lock is kept" locks_free
rm -f "$WORK/listed"   # the first look again without the mount: late is taken late, at the second look
rm_app run remove app --delete-data
check_eq "free: exit 0" 0 "$rc"
check_eq "locked late: it was locked when the share was taken away" "share photos storage=held late=locked" "$(grep '^share ' "$CHANGES")"
check "the list was read twice" test -e "$WORK/listed"

echo "-- a share on a data pool that only the second look finds"
fresh; : > "$WORK/net-late"
rm_app run remove app --delete-data
check_eq "refused: exit 1" 1 "$rc"
check_match "it says to run it again" "What the run removes changed while it was locked: run it again\. Nothing was changed\." "$out"
check "nothing was changed" no_changes
check "the locks are free afterwards" locks_free

echo "-- an instance that is back after the locked look is left alone"
fresh; failed_job
echo 2 > "$WORK/unknown/app"   # Incus cannot tell at the two looks of the lock, the instance is there at the third
recover run cleanup "$FJ"
check_eq "the run ends as one that could not remove everything: exit 1" 1 "$rc"
check_match "it names the instance" "The instance app came back after the run was locked: run it again\." "$out"
check_match "and goes on line by line" "Some of it could not be removed" "$out"
check "the instance was not deleted" test -e "$WORK/ct/app"
check_eq "Incus was asked for no delete" "" "$(grep '^incus delete' "$CHANGES")"
check "the lines before it were removed" grep -qx 'service app' "$CHANGES"
check "the locks are free afterwards" locks_free

echo "-- the run form at a terminal: one failure line"
fresh
hold_with app
at_terminal apps-remove.sh run remove app
check "remove: refused with one line that names the holder" one_line "'app' is being changed by manage-ct\.sh"
check "nothing was changed" no_changes
release_instance
fresh; failed_job
hold_with app
at_terminal apps-recover.sh run cleanup "$FJ"
check "clean-up: refused with one line that names the holder" one_line "'app' is being changed by manage-ct\.sh"
check "nothing was changed" no_changes
release_instance

echo "-- the storage lock comes first"
fresh
hold_storage
timeout 60 bash "$SCRIPTS/apps-remove.sh" run remove app --delete-data >"$WORK/bg.out" 2>&1 </dev/null &
BG=$!
sleep 2
check "nothing is changed while the storage lock is taken" no_changes
check "the service description is still there" test -e "$HS_SERVICES_DIR/app.toml"
check "no instance lock is taken while it waits" instances_free
release_storage
rc=0; wait "$BG" || rc=$?
check_eq "when it is free the job goes on: exit 0" 0 "$rc"
check_eq "and share-delete ran under both locks" "share photos storage=held other=locked" "$(grep '^share ' "$CHANGES")"
check "the instance was deleted under its lock" grep -q '^incus delete -f app locked via=1 storage=held$' "$CHANGES"
check "the locks are free afterwards" locks_free
# a lock that stays taken: the text and the wait of share-delete.sh, and no instance lock was asked for
mkdir -p "$WORK/busy"
printf '#!/usr/bin/env bash\necho "$*" >> "$WORK/waited"\nexit 1\n' > "$WORK/busy/flock"
/usr/bin/chmod +x "$WORK/busy/flock"
fresh; rm -f "$WORK/waited"; rm -rf "$HS_ILOCK_DIR"
PATH=$WORK/busy:$PATH rm_app run remove app --delete-data
check_eq "waits 600 s for the storage lock" "-w 600 9" "$(cat "$WORK/waited" 2>/dev/null)"
check_eq "a lock that stays taken: exit 1" 1 "$rc"
check_match "the text is the one of before" "Parity sync, cache mover or a rename is running, try again later\." "$out"
check "nothing was changed" no_changes
check "no instance lock file was made" test ! -e "$HS_ILOCK_DIR/instance"

echo "-- a share is on the data pool by the role of its pool, not by the name of the folder"
# a data pool that is called fast, and an apps pool that is called tank
printf 'pools = { fast = { role = "data", kind = "zfs" }, tank = { role = "apps", kind = "zfs" } }\n' > "$WORK/pools-machine.toml"
export HS_MACHINE_FILE=$WORK/pools-machine.toml HS_POOLS_ROOT=$WORK/poolroot
PHOTOS=$HS_FAST/shares/photos
fresh
rm_app run remove app --delete-data
check_eq "a share on a data pool named fast: exit 0" 0 "$rc"
check_eq "it ran under the storage lock and the lock of its mount" "share photos storage=held other=locked" "$(grep '^share ' "$CHANGES")"
PHOTOS=$WORK/poolroot/tank/shares/photos
fresh
rm_app run remove app --delete-data
check_eq "a share on an apps pool: exit 0" 0 "$rc"
check_eq "it ran without the storage lock, under the lock of its mount" "share photos storage=free other=locked" "$(grep '^share ' "$CHANGES")"
check "the locks are free afterwards" locks_free
export HS_MACHINE_FILE=$WORK/no-machine.toml; unset HS_POOLS_ROOT
PHOTOS=$HS_BULK/shares/photos

echo "-- an app without a ledger: its instance is locked"
fresh; rm -rf "$HS_STATE_DIR/apps"; rm -f "$HS_SERVICES_DIR/app.toml"
hold_with app
rm_app run remove app
check_busy "the instance is held: refused"
check "nothing was changed" no_changes
release_instance
rm_app run remove app
check_eq "free: exit 0" 0 "$rc"
check "the instance is deleted through ict, under its lock" grep -q '^incus delete -f app locked via=1 storage=free$' "$CHANGES"
check "the locks are free afterwards" locks_free

echo "-- clean-up after a failed install"
fresh; failed_job
hold_with app
recover run cleanup "$FJ"
check_busy "the instance is held: refused"
check "nothing was changed" no_changes
check "the instance and the description are there" test -e "$WORK/ct/app" -a -e "$HS_SERVICES_DIR/app.toml"
release_instance
fresh; failed_job
sum=$(sum_of)
hold_with app
recover run cleanup "$FJ"
check_eq "refused again: the ledger is as it was" "$sum" "$(sum_of)"
release_instance
recover run cleanup "$FJ"
check_eq "free: exit 0" 0 "$rc"
check "the instance is deleted through ict, under its lock" grep -q '^incus delete -f app locked via=1 storage=free$' "$CHANGES"
check "the locks are free afterwards" locks_free
fresh; failed_job
hold_with other
recover run cleanup "$FJ" --delete-data
check_busy "with the data: the instance that mounts the share is held: refused"
check "before the first line: nothing was changed" no_changes
release_instance
fresh; failed_job
hold_storage
timeout 60 bash "$SCRIPTS/apps-recover.sh" run cleanup "$FJ" --delete-data >"$WORK/bg.out" 2>&1 </dev/null &
BG=$!
sleep 2
check "nothing is changed while the storage lock is taken" no_changes
release_storage
rc=0; wait "$BG" || rc=$?
check_eq "when it is free the job goes on: exit 0" 0 "$rc"
check_eq "share-delete ran under both locks" "share photos storage=held other=locked" "$(grep '^share ' "$CHANGES")"
check "every change of an instance came through ict" all_via_ict
check "the locks are free afterwards" locks_free

echo "-- a request from the web: refused before a job starts, and it keeps nothing"
fresh
hold_with app
rm_app start remove app --confirm app
check_busy "remove: the instance is held: refused"
check "no job was started" test ! -s "$JOBLOG"
release_instance
rm_app start remove app --confirm app
check_eq "free: it starts the job" 0 "$rc"
check "a job was started" grep -q 'apps-remove.sh run remove app' "$JOBLOG"
check "the request keeps no lock" locks_free
check "and changed nothing" no_changes
fresh
hold_with other
rm_app start remove app --delete-data --confirm app --confirm-data app
check_busy "remove with the data: the instance that mounts the share is held: refused"
check "no job was started" test ! -s "$JOBLOG"
release_instance
hold_storage
: > "$JOBLOG"
rm_app start remove app --delete-data --confirm app --confirm-data app
check_eq "the storage lock taken does not refuse a request: the job waits as before" 0 "$rc"
check "a job was started" grep -q 'apps-remove.sh run remove app --delete-data' "$JOBLOG"
release_storage
fresh; failed_job
hold_with app
recover start cleanup "$FJ" --confirm app
check_busy "clean-up: the instance is held: refused"
check "no job was started" test ! -s "$JOBLOG"
release_instance
recover start cleanup "$FJ" --confirm app
check_eq "free: it starts the job" 0 "$rc"
check "a job was started" grep -q 'apps-recover.sh run cleanup' "$JOBLOG"
check "the request keeps no lock" locks_free
check "and changed nothing" no_changes
fresh; rm -rf "$HS_ILOCK_DIR"
rm_app plan remove app --delete-data
check_eq "a plan takes no lock and answers" 0 "$rc"
check "no lock file was made" test ! -e "$HS_ILOCK_DIR/instance"

finish

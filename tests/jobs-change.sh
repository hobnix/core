#!/usr/bin/env bash
# hs sys jobs plan|start (scripts/jobs-change.sh): stopping a running job and running a scheduled one now. Fake jobs.sh and systemctl: no root, no systemd.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en
unset HS_CALLER HS_GUIDED_TTY
cat > "$WORK/jobs" <<'FAKE'
#!/usr/bin/env bash
case "$1 $2" in
  "--show hs-job-system-sync-bulk-0300.service") printf 'unit\t%s\ndescription\tUpdate the parity\nstate\trunning\n' "$2" ;;
  "--show hs-job-pool-bulk-replace-0310.service") printf 'unit\t%s\ndescription\tReplace a disk\nstate\trunning\n' "$2" ;;
  "--show hs-job-gc-0320.service") printf 'unit\t%s\ndescription\tClean up old generations\nstate\trunning\n' "$2" ;;
  "--show hs-job-gc-0330.service"|"--show hs-job-gc-0340.service") printf 'unit\t%s\ndescription\tClean up old generations\nstate\trunning\n' "$2" ;;
  "--show hs-backup.service") printf 'unit\t%s\ndescription\tNightly backup\nstate\tok\nexit\t0\n' "$2" ;;
  "--show hs-selftest-short.service") printf 'unit\t%s\ndescription\tShort self-tests\nstate\tnever\n' "$2" ;;
  "--show hs-health-check.service") printf 'unit\t%s\ndescription\tHealth check\nstate\trunning\n' "$2" ;;
  "--show hs-gone.service") printf 'unit\t%s\nstate\tunknown\n' "$2" ;;
  "--show hs-job-old.service") printf 'unit\t%s\ndescription\tAn old job\nstate\tok\n' "$2" ;;
  "--list "*|"--list ") printf 'hs-backup.service\tNightly backup\t05.10. 04:00\t04.10. 04:00\tok\nhs-selftest-short.service\tShort self-tests\t10.10. 01:30\t-\tnever\nhs-health-check.service\tHealth check\t05.10. 05:00\t-\tok\n' ;;
esac
FAKE
cat > "$WORK/systemctl" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$(dirname "$0")/sysctl-calls"
FAKE
chmod +x "$WORK/jobs" "$WORK/systemctl"
export HS_JOBS=$WORK/jobs HS_SYSTEMCTL=$WORK/systemctl
run() { rc=0; out=$(timeout 20 bash "$SCRIPTS/jobs-change.sh" "$@" </dev/null 2>/dev/null) || rc=$?; }
has() { grep -q -- "$1" <<<"$out"; }
T=$'\t'

echo "-- stopping"
run plan stop hs-job-gc-0320
check_eq "stop a plain job: exit 0" 0 "$rc"
has "^heading${T}stop Clean up old generations$" && has "^command${T}.*systemctl stop hs-job-gc-0320.service$" && has "^note${T}What the job did already stays done" && has "^long${T}no$" && pass "stop: heading, command, note, short" || fail "stop: $out"
has "^danger\|^confirm_name" && fail "a plain job is not red" || pass "a plain job is not red"
run plan stop hs-job-system-sync-bulk-0300.service
has "^danger${T}Stopping 'Update the parity' half way" && has "^confirm_name${T}stop$" && has "next scheduled run does the work again" && pass "a parity sync is red, the word is stop" || fail "sync: $out"
run plan stop hs-job-pool-bulk-replace-0310
has "^danger${T}" && has "^confirm_name${T}stop$" && pass "a pool change is red" || fail "pool: $out"
run plan stop hs-backup
check_eq "a job that does not run cannot be stopped" 1 "$rc"
has "is not running" && pass "says why" || fail "not running: $out"
run plan stop hs-gone
check_eq "an unknown job" 1 "$rc"
run plan stop sshd
check_eq "only hs-* units" 1 "$rc"
run plan stop 'hs-x/../y'
check_eq "no path tricks" 1 "$rc"
rm -f "$WORK/sysctl-calls"
run start stop hs-job-gc-0320
check_eq "start stop: exit 0" 0 "$rc"
check_eq "stop is done at once" "status${T}done" "$out"
check_eq "systemctl stop was called" "stop hs-job-gc-0320.service" "$(cat "$WORK/sysctl-calls")"
rm -f "$WORK/sysctl-calls"
run start stop hs-job-system-sync-bulk-0300
check_eq "a red stop without the word is refused" 1 "$rc"
[ ! -e "$WORK/sysctl-calls" ] && pass "nothing was stopped" || fail "systemctl was called"
run start stop hs-job-system-sync-bulk-0300 --confirm nope
check_eq "the wrong word is refused" 1 "$rc"
run start stop hs-job-system-sync-bulk-0300 --confirm stop
check_eq "the word stops it" 0 "$rc"
check_eq "systemctl stop of the sync" "stop hs-job-system-sync-bulk-0300.service" "$(cat "$WORK/sysctl-calls")"

echo "-- the job record"
export HS_JOBS_DIR=$WORK/jobsdir
JR="python3 $SCRIPTS/job-record.py"
rid=$($JR new --slug gc --desc "Clean up old generations" --unit hs-job-gc-0320 --initiator alice); $JR run "$rid"
run plan stop hs-job-gc-0320
has "^note${T}The job shows as running with the stop request until it has stopped" && pass "plan: the record note" || fail "record note: $out"
run plan stop hs-health-check
has "stop request" && fail "no record, no note" || pass "no record, no note"
# ADR 0038 JR18: while systemctl stop runs, the record is still running and carries the request; cancelled only after the stop
cat > "$WORK/systemctl-peek" <<PEEK
#!/usr/bin/env bash
id=\$(python3 "$SCRIPTS/job-record.py" find-unit "\$2")
python3 "$SCRIPTS/job-record.py" get "\$id" | python3 -c 'import json,sys; r=json.load(sys.stdin); print(r["state"], "request" if r.get("cancel") else "none")' > "$WORK/peek"
printf '%s\n' "\$*" >> "$WORK/sysctl-calls"
PEEK
chmod +x "$WORK/systemctl-peek"
pid=$($JR new --slug gc --desc "Clean up old generations" --unit hs-job-gc-0350 --initiator alice); $JR run "$pid"
cat > "$WORK/jobs-peek" <<'FAKE'
#!/usr/bin/env bash
printf 'unit\t%s\ndescription\tClean up old generations\nstate\trunning\n' "$2"
FAKE
chmod +x "$WORK/jobs-peek"
HS_JOBS=$WORK/jobs-peek HS_SYSTEMCTL=$WORK/systemctl-peek SUDO_USER=carol run start stop hs-job-gc-0350
check_eq "during the stop the record is running with the request" "running request" "$(cat "$WORK/peek" 2>/dev/null)"
check_eq "after the stop it is cancelled" cancelled "$($JR get "$pid" | python3 -c 'import json,sys; print(json.load(sys.stdin)["state"])')"
rm -f "$WORK/sysctl-calls"
SUDO_USER=carol run start stop hs-job-gc-0320
check_eq "start stop with a record: exit 0" 0 "$rc"
check_eq "start stop with a record: output unchanged" "status${T}done" "$out"
check_eq "the record is cancelled" cancelled "$($JR get "$rid" | python3 -c 'import json,sys; print(json.load(sys.stdin)["state"])')"
check_eq "cancelled by the caller, safe" "carol True" "$($JR get "$rid" | python3 -c 'import json,sys; c=json.load(sys.stdin)["cancel"]; print(c["requested_by"], c["safe"])')"
check_eq "systemctl stop still ran" "stop hs-job-gc-0320.service" "$(cat "$WORK/sysctl-calls")"
rid2=$($JR new --slug system-sync-bulk --desc "Update the parity" --unit hs-job-system-sync-bulk-0300 --initiator alice); $JR run "$rid2"
rm -f "$WORK/sysctl-calls"
SUDO_USER=carol run start stop hs-job-system-sync-bulk-0300 --confirm stop
check_eq "a red stop with a record: exit 0" 0 "$rc"
check_eq "a red stop is not safe" "False" "$($JR get "$rid2" | python3 -c 'import json,sys; print(json.load(sys.stdin)["cancel"]["safe"])')"
rm -f "$WORK/sysctl-calls"
run start stop hs-job-gc-0320
check_eq "a finished record does not stop systemctl" "stop hs-job-gc-0320.service" "$(cat "$WORK/sysctl-calls")"
# the stop fails: the job still runs, so the record must not say cancelled and no job.cancelled is written (#135)
EVDB=$(cygpath -m "$WORK/ev.db" 2>/dev/null || echo "$WORK/ev.db")
rid3=$($JR new --slug gc --desc "Clean up old generations" --unit hs-job-gc-0330 --initiator alice); $JR run "$rid3"
printf '#!/usr/bin/env bash\nexit 1\n' > "$WORK/systemctl-bad"; chmod +x "$WORK/systemctl-bad"
HS_EVENT_NOROOT=1 HS_STATE_DB="$EVDB" HS_SYSTEMCTL="$WORK/systemctl-bad" SUDO_USER=carol run start stop hs-job-gc-0330
check_eq "a failed stop is refused" 1 "$rc"
check_match "a failed stop is refused with job.systemctl-failed" $'code\tjob.systemctl-failed' "$out"; python3 "$SCRIPTS/errors-doc-gen.py" codes | grep -qxF job.systemctl-failed && pass "job.systemctl-failed is in the catalogue" || fail "job.systemctl-failed is not in the catalogue"
check_eq "a failed stop leaves the record running" running "$($JR get "$rid3" | python3 -c 'import json,sys; print(json.load(sys.stdin)["state"])')"
check_eq "a failed stop takes the request back" None "$($JR get "$rid3" | python3 -c 'import json,sys; print(json.load(sys.stdin)["cancel"])')"
check_eq "a failed stop writes no job.cancelled" 0 "$(HS_STATE_DB="$EVDB" python3 "$SCRIPTS/state-db.py" event-list 20 2>/dev/null | grep -c job.cancelled)"
rid4=$($JR new --slug gc --desc "Clean up old generations" --unit hs-job-gc-0340 --initiator alice); $JR run "$rid4"
HS_EVENT_NOROOT=1 HS_STATE_DB="$EVDB" SUDO_USER=carol run start stop hs-job-gc-0340
check_eq "a good stop writes job.cancelled with the id" 1 "$(HS_STATE_DB="$EVDB" python3 "$SCRIPTS/state-db.py" event-list 20 2>/dev/null | grep job.cancelled | grep -c "$rid4")"

echo "-- a core job (it has details): hobnix job stop decides by the class of its running step"
cat > "$WORK/hobnix-fake" <<FAKE
#!/usr/bin/env bash
[ "\$1" = job ] && [ "\$2" = stop ] || exit 1
printf '%s\n' "\$*" >> "$WORK/hobnix-calls"
case "\$HS_FAKE_STOP" in
  never) echo "hobnix: test change cannot be stopped in this step; it ends by itself" >&2; exit 1 ;;
  *) [ "\$4" = --plan ] && echo "\$HS_FAKE_STOP" || echo "\$HS_FAKE_STOP" | sed 's/^now\$/stopped/' ;;
esac
FAKE
chmod +x "$WORK/hobnix-fake"
cid=$($JR new --slug core --desc "A core job" --unit hs-job-gc-0360 --initiator alice); $JR run "$cid"
: > "$HS_JOBS_DIR/$cid.details"
rm -f "$WORK/sysctl-calls" "$WORK/hobnix-calls"
HS_JOBS=$WORK/jobs-peek HOBNIX_BIN=$WORK/hobnix-fake HS_FAKE_STOP=at-safe-point run plan stop hs-job-gc-0360
check_eq "core plan: exit 0" 0 "$rc"
has "^note${T}It stops at its next safe point" && pass "core plan: the safe point note" || fail "core plan: $out"
HS_JOBS=$WORK/jobs-peek HOBNIX_BIN=$WORK/hobnix-fake HS_FAKE_STOP=at-safe-point SUDO_USER=carol run start stop hs-job-gc-0360
check_eq "core start: status done" "status${T}done" "$out"
check_eq "core start: hobnix job stop with the caller" "job stop $cid --by carol" "$(tail -n 1 "$WORK/hobnix-calls")"
[ ! -e "$WORK/sysctl-calls" ] && pass "core start: no systemctl stop of its own" || fail "core start called systemctl"
# #1565: hobnix writes the one job.cancelled of a core stop, so the shell writes none
HS_EVENT_NOROOT=1 HS_STATE_DB="$EVDB" HS_JOBS=$WORK/jobs-peek HOBNIX_BIN=$WORK/hobnix-fake HS_FAKE_STOP=now SUDO_USER=carol run start stop hs-job-gc-0360
check_eq "core stop: status done" "status${T}done" "$out"
check_eq "core stop: no job.cancelled from the shell" 0 "$(HS_STATE_DB="$EVDB" python3 "$SCRIPTS/state-db.py" event-list 20 2>/dev/null | grep job.cancelled | grep -c "$cid")"
HS_JOBS=$WORK/jobs-peek HOBNIX_BIN=$WORK/hobnix-fake HS_FAKE_STOP=never run plan stop hs-job-gc-0360
check_eq "a never step is refused" 1 "$rc"
check_match "with job.cannot-stop and the reason" $'code\tjob.cannot-stop' "$out"
has "^reason${T}test change cannot be stopped in this step" && pass "the reason is hobnix's" || fail "never: $out"
HS_JOBS=$WORK/jobs-peek HOBNIX_BIN=$WORK/hobnix-fake HS_FAKE_STOP=now HS_ACTOR=anna SUDO_USER=carol run start stop hs-job-gc-0360
check_eq "core stop from the web: by the signed-in person" "job stop $cid --by anna" "$(tail -n 1 "$WORK/hobnix-calls")"
unset HS_JOBS_DIR

echo "-- a stop refreshes the area of the job, everything when the unit names no area"
refreshed() {   # refreshed <unit> [--confirm stop]: what the stop asked to be read again
  rm -f "$WORK/live.log"
  HS_JOBS=$WORK/jobs-peek HS_LIVE_LOG="$WORK/live.log" run start stop "$@"
  cat "$WORK/live.log" 2>/dev/null
}
check_eq "a pool job" "@disks" "$(refreshed hs-job-pool-bulk-replace-0310 --confirm stop)"
check_eq "a docker-app job" "@instances" "$(refreshed hs-job-docker-app-stop-arr-0310)"
check_eq "a job of no known area" "--all" "$(refreshed hs-job-gc-0320)"
check_eq "a refused stop refreshes nothing" "" "$(refreshed hs-job-pool-bulk-replace-0310)"

echo "-- running a scheduled job now"
run plan run hs-selftest-short
check_eq "run: exit 0" 0 "$rc"
has "^heading${T}run Short self-tests now$" && has "^command${T}.*systemctl start --no-block hs-selftest-short.service$" && has "^long${T}yes$" && has "timer keeps its schedule" && pass "run: heading, command, long, the timer stays" || fail "run: $out"
has "^danger" && fail "run is not red" || pass "run is not red"
run plan run hs-health-check
check_eq "a job that runs already" 1 "$rc"
has "running already" && pass "says so" || fail "running already: $out"
run plan run hs-job-old
check_eq "a job without a timer is not run again" 1 "$rc"
has "not a scheduled job" && pass "says so" || fail "no timer: $out"
run plan run hs-gone
check_eq "an unknown job" 1 "$rc"
rm -f "$WORK/sysctl-calls"
run start run hs-backup.service
check_eq "start run: exit 0" 0 "$rc"
check_eq "start run prints the unit to follow" "status${T}started
unit${T}hs-backup.service" "$out"
check_eq "systemctl start --no-block" "start --no-block hs-backup.service" "$(cat "$WORK/sysctl-calls")"

echo "-- the usual refusals"
run plan fly hs-backup
check_eq "an unknown action" 1 "$rc"
run plan stop hs-job-gc-0320 --bogus
check_eq "an unknown option" 1 "$rc"

finish

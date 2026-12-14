#!/usr/bin/env bash
# scripts/apps-recover.sh reads the failed record and the other install jobs of the same app through jobs.sh (ADR 0043 S2b), not from the job
# folder: a failed install can be retried, and is refused when a later run of the same app finished or is running. A stand-in for apps-change.sh
# gives the plan. No root, no git, no systemd.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en HS_JOBS_DIR=$WORK/jobs HS_STATE_DIR=$WORK/state HS_JOB_RATE=0
mkdir -p "$HS_JOBS_DIR" "$HS_STATE_DIR"
W="python3 $SCRIPTS/job-record.py"
printf '#!/usr/bin/env bash\necho "plan stand-in $*"\n' > "$WORK/change.sh"
export HS_APPS_CHANGE=$WORK/change.sh
R() { bash "$SCRIPTS/apps-recover.sh" "$@" 2>&1 </dev/null; }

install_job() {   # install_job <description> <state> -> the id; the result of a failed one names the failed step
  local id
  id=$($W new --slug app-install-demo --desc "$1" --unit hs-job-x --source cli --initiator t)
  $W run "$id"
  case "$2" in
    failed) $W result "$id" --json '{"status":"failed","failed_step":"run","reason":"boom","tail":"t","package":"demo","repo":"r","tag":"v1","instance":"demo"}'; $W finish "$id" 1 ;;
    ok) $W result "$id" --json '{"status":"ok","package":"demo","instance":"demo"}'; $W finish "$id" 0 ;;
    running) ;;
  esac
  echo "$id"
}

failed=$(install_job "hs apps install demo" failed)
echo "-- a failed install with no other run can be retried"
out=$(R plan retry "$failed")
check_match "the plan of the install is asked for" "plan stand-in plan install demo" "$out"
check_match "and says where it starts again" "retry_from.run" "$out"
check_match "an unknown job is refused" "There is no job" "$(R plan retry 20260101-000000-none-abcd || true)"

echo "-- a later run of the same app"
sleep 1
later=$(install_job "hs apps install demo" ok)
check_match "a finished run of the app refuses the retry" "installed or being installed by another run" "$(R plan retry "$failed" || true)"
rm -f "$HS_JOBS_DIR/$later.json" "$HS_JOBS_DIR/$later.lock"
check_match "without it the retry is possible again" "retry_from.run" "$(R plan retry "$failed")"
sleep 1
running=$(install_job "hs apps install demo" running)
check_match "a running install of the app refuses the retry" "installed or being installed by another run" "$(R plan retry "$failed" || true)"
rm -f "$HS_JOBS_DIR/$running.json" "$HS_JOBS_DIR/$running.lock"

echo "-- the job that did not fail"
fine=$(install_job "hs apps install demo" ok)
check_match "is refused as not failed" "did not fail" "$(R plan retry "$fine" || true)"
finish

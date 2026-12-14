#!/usr/bin/env bash
# The failure push of a job unit (ADR 0038 JR23, #1339): scripts/job-failure-push.sh with a stand-in notify.sh that writes what it was
# asked to send. A failed quick core job stays quiet while a web session of its starter was seen in the last 60 seconds; every other case pushes.
set -uo pipefail
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
trap cleanup EXIT
have python3 || { skip "no python3"; finish; exit $?; }

s=$WORK/scripts; mkdir -p "$s"
cp "$SCRIPTS/job-failure-push.sh" "$SCRIPTS/jobs.sh" "$SCRIPTS/job-record.py" "$SCRIPTS/job-records.py" "$s/"   # the record is read through jobs.sh (ADR 0043)
ln -s "$SCRIPTS/lib" "$s/lib"
printf '%s\n' '#!/usr/bin/env bash' "printf '%s|' \"\$@\" >> \"$WORK/pushes\"; echo >> \"$WORK/pushes\"" > "$s/notify.sh"
export HS_JOBS_DIR=$WORK/jobs HS_WEB_SESSION_FILE=$WORK/sessions.json
mkdir -p "$HS_JOBS_DIR"

sessions() {   # sessions <user> <seconds ago>
  python3 - "$1" "$2" > "$HS_WEB_SESSION_FILE" <<'PY'
import json, sys, time
print(json.dumps({"a" * 64: {"user": sys.argv[1], "realm": "local", "created": time.time() - 900, "seen": time.time() - float(sys.argv[2])}}))
PY
}
job() {   # job <id> <source> <initiator> <long> <destructive> [nodetails]
  printf '{"id":"%s","source":"%s","initiator":"%s"}\n' "$1" "$2" "$3" > "$HS_JOBS_DIR/$1.json"
  [ -n "${6:-}" ] || printf '{"version":1,"operation":"instance start","long":%s,"destructive":%s}\n' "$4" "$5" > "$HS_JOBS_DIR/$1.details"
}
pushes_after() {   # pushes_after <unit>: how many pushes the unit made
  : > "$WORK/pushes"
  bash "$s/job-failure-push.sh" "$1"
  wc -l < "$WORK/pushes" | tr -d ' '
}

sessions alice 5
job 20260101-000001-job-aaaa web alice false false
check_eq "a quick job of a person with a page open is quiet" 0 "$(pushes_after hs-job-20260101-000001-job-aaaa)"
sessions alice 120
check_eq "the page was last seen 120 s ago: it pushes" 1 "$(pushes_after hs-job-20260101-000001-job-aaaa)"
sessions bob 5
check_eq "the page open is somebody else's: it pushes" 1 "$(pushes_after hs-job-20260101-000001-job-aaaa)"
sessions WORKGROUP\\Alice 5
check_eq "a domain session of the same login counts" 0 "$(pushes_after hs-job-20260101-000001-job-aaaa)"
sessions alice 5
job 20260101-000002-job-aaaa web alice true false
check_eq "a long job always pushes" 1 "$(pushes_after hs-job-20260101-000002-job-aaaa)"
job 20260101-000003-job-aaaa web alice false true
check_eq "a destructive job always pushes" 1 "$(pushes_after hs-job-20260101-000003-job-aaaa)"
job 20260101-000004-job-aaaa timer alice false false
check_eq "a job a timer started always pushes" 1 "$(pushes_after hs-job-20260101-000004-job-aaaa)"
job 20260101-000005-job-aaaa web alice false false nodetails
check_eq "a shell job (no details file) pushes as before" 1 "$(pushes_after hs-job-20260101-000005-job-aaaa)"
printf 'not json' > "$HS_WEB_SESSION_FILE"
check_eq "a session file that cannot be read pushes" 1 "$(pushes_after hs-job-20260101-000001-job-aaaa)"
rm -f "$HS_WEB_SESSION_FILE"
check_eq "no session file pushes" 1 "$(pushes_after hs-job-20260101-000001-job-aaaa)"
check_eq "an unknown unit pushes" 1 "$(pushes_after hs-mac)"
check_match "the text is the one of before" ': hs-mac failed\|The scheduled job hs-mac failed\. Details: journalctl -u hs-mac\|high' "$(cat "$WORK/pushes")"
finish

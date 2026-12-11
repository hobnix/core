#!/usr/bin/env bash
# scripts/job-record.py (the job record writer, ADR 0004) and its use in hs_job: new/run/step/progress/finish/get,
# field names, atomic write, rate limit, retention, no argv in the file, a bad directory. No root, no systemd.
set -uo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d); export T; trap 'rm -rf "$T"' EXIT
export HS_JOBS_DIR="$T/jobs" HS_STATE_DIR="$T/state" HS_JOB_RATE=60   # long: the rate limit test must not depend on how fast python starts
W="python3 $here/scripts/job-record.py"
fail=0
check() { if [ "$2" = "$3" ]; then echo "ok:   $1"; else echo "FAIL: $1 (got: $3 | want: $2)"; fail=1; fi; }
# jq-free JSON reader: field path like step.n; prints "null" for an absent value
jf() { python3 -c 'import json,sys
v=json.load(open(sys.argv[1]))
for k in sys.argv[2].split("."): v=None if v is None else v.get(k)
print("null" if v is None else v)' "$HS_JOBS_DIR/$1.json" "$2"; }

id=$($W new --slug "pool-sync" --desc "hs pool sync" --unit hs-job-pool-sync-120000 --source cli --initiator alice)
check "new prints an id of the right shape" "1" "$(grep -cE '^[0-9]{8}-[0-9]{6}-pool-sync-[a-z]{4}$' <<<"$id")"
check "a new record is queued" "queued" "$(jf "$id" state)"
check "unit stored" "hs-job-pool-sync-120000" "$(jf "$id" unit)"
check "initiator stored" "alice" "$(jf "$id" initiator)"
check "version is 1" "1" "$(jf "$id" version)"
$W key "$id" "pool sync tank" >/dev/null
check "the row key is stored" "pool sync tank" "$(jf "$id" key)"
$W key "$id" 'bad;$(x) key' >/dev/null
check "a key keeps only its characters" "badx key" "$(jf "$id" key)"
$W key "$id" "pool sync tank" >/dev/null
check "fields are exactly the ADR list" "id,slug,description,source,initiator,unit,queued,started,ended,state,exit,step,progress,error,result,cancel,version,parent,kind,waiting,key" \
  "$(python3 -c 'import json,sys; print(",".join(json.load(open(sys.argv[1]))))' "$HS_JOBS_DIR/$id.json")"
check "absent values are null" "null" "$(jf "$id" started)"
check "directory mode 0755" "755" "$(stat -c %a "$HS_JOBS_DIR")"
check "file mode 0644" "644" "$(stat -c %a "$HS_JOBS_DIR/$id.json")"

$W run "$id"
check "run sets running" "running" "$(jf "$id" state)"
check "run sets started" "1" "$(jf "$id" started | grep -cE '^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z$')"

$W step "$id" 1 3 "Copy data"
check "step n" "1" "$(jf "$id" step.n)"
check "step of" "3" "$(jf "$id" step.of)"
check "step text" "Copy data" "$(jf "$id" step.text)"

$W progress "$id" 10 100 files
$W progress "$id" 20 100 files   # inside the rate window: ignored
check "progress is rate limited" "10" "$(jf "$id" progress.done)"
$W progress "$id" 100 100 files  # the last one always goes through
check "progress DONE == TOTAL is not limited" "100" "$(jf "$id" progress.done)"
check "progress unit" "files" "$(jf "$id" progress.unit)"

$W finish "$id" 0
check "finish 0 is ok" "ok" "$(jf "$id" state)"
check "finish stores exit" "0" "$(jf "$id" exit)"
check "finish sets ended" "1" "$(jf "$id" ended | grep -c '^20')"
check "ok has no error" "null" "$(jf "$id" error)"
check "get prints valid JSON" "ok" "$($W get "$id" | python3 -c 'import json,sys; print(json.load(sys.stdin)["state"])')"
check "no temporary file is left" "0" "$(find "$HS_JOBS_DIR" -name '*.tmp' | wc -l)"

id2=$($W new --slug bad --desc "bad one" --unit u --source web --initiator "")
$W run "$id2"; $W finish "$id2" 3
check "finish 3 is failed" "failed" "$(jf "$id2" state)"
check "failed error category" "exit" "$(jf "$id2" error.category)"
check "failed error message" "exit status 3" "$(jf "$id2" error.message)"
check "empty initiator is null" "null" "$(jf "$id2" initiator)"
# a failed job ends on refuse_code (ADR 0028): the record's error gets the code, the shape of the row stays
check "a failure without a code has no error.code" "null" "$(jf "$id2" error.code)"
id3=$($W new --slug refused --desc "refused one" --unit u --source web --initiator "")
$W run "$id3"
# a stand-in job unit: its shell is HS_JOB_PID, the job's own script is its child; event_emit is stubbed to log the payload
mkdir -p "$T/lib" "$T/bin"
cp "$here/scripts/lib/job.sh" "$here/scripts/lib/refuse-code.sh" "$here/scripts/lib/error-codes.tsv" "$T/lib/"; cp "$here/scripts/job-record.py" "$T/"
printf 'event_emit() { printf "%%s\\n" "$*" >>"$T/events.log"; }\n' >"$T/lib/event.sh"
printf '. "%s/lib/refuse-code.sh"\nrefuse_code name.invalid "bad"\n' "$T" >"$T/bin/refuse.sh"
printf '. "%s/lib/refuse-code.sh"\nout=$(bash "%s/bin/refuse.sh") || true\nexit 1\n' "$T" "$T" >"$T/bin/caught.sh"
unit() { HS_JOB_ID=$1 HS_JOB_RECORD=python HS_JOB_NOBUMP=1 bash -c 'HS_JOB_PID=$$; export HS_JOB_PID; bash "$2"; rc=$?; . "$1/lib/job.sh"; hs_job_record finish "$HS_JOB_ID" "$rc"' _ "$T" "$3" >/dev/null 2>&1; }
unit "$id3" x "$T/bin/refuse.sh"
check "the failed record carries the code" "name.invalid" "$(jf "$id3" error.code)"
check "the failed record keeps its category" "exit" "$(jf "$id3" error.category)"
check "the job.failed event carries the code" "1" "$(grep -c 'job.failed .*"code":"name.invalid"' "$T/events.log")"
check "the code file is gone" "0" "$(ls "$HS_JOBS_DIR"/*.code "$HS_JOBS_DIR"/.code.* 2>/dev/null | wc -l)"
# a refusal the job catches in a child does not name the job's code
id4=$($W new --slug caught --desc "caught one" --unit u --source web --initiator ""); $W run "$id4"
unit "$id4" x "$T/bin/caught.sh"
check "a caught refusal leaves no error.code" "null" "$(jf "$id4" error.code)"
check "a caught refusal leaves no code file" "0" "$(ls "$HS_JOBS_DIR"/*.code 2>/dev/null | wc -l)"
# a stale code file does not outlive a successful finish
id5=$($W new --slug fine --desc "fine one" --unit u --source web --initiator ""); $W run "$id5"
printf 'name.invalid\n' >"$HS_JOBS_DIR/$id5.code"
( . "$T/lib/job.sh"; HS_JOB_RECORD=python HS_JOB_NOBUMP=1 hs_job_record finish "$id5" 0 >/dev/null 2>&1 )
check "a successful finish removes the code file" "0" "$(ls "$HS_JOBS_DIR"/*.code 2>/dev/null | wc -l)"
check "a successful job has no error" "null" "$(jf "$id5" error)"
check "the code is in the catalogue" "name.invalid" "$(python3 "$here/scripts/errors-doc-gen.py" codes | grep -xF name.invalid)"
check "ids differ" "1" "$([ "$id" != "$id2" ] && echo 1 || echo 0)"


# errors: one line on stderr, exit 1
err=$($W get "20200101-000000-nope-abcd" 2>&1 >/dev/null); rc=$?
check "get of a missing record exits 1" "1" "$rc"
check "the error is one line" "1" "$(printf '%s\n' "$err" | wc -l)"
echo '{not json' > "$HS_JOBS_DIR/20200101-000000-junk-abcd.json"
$W get 20200101-000000-junk-abcd >/dev/null 2>&1; check "bad JSON exits 1" "1" "$?"
touch "$T/afile"
HS_JOBS_DIR="$(cygpath -m "$T" 2>/dev/null || echo "$T")/afile/sub" $W new --slug x --desc d --unit u --source cli --initiator "" >/dev/null 2>&1
check "an unusable directory exits 1" "1" "$?"

# retention: beyond the newest 200 and older than 30 days goes; old but within 200 stays
export HS_JOBS_DIR="$T/ret"; mkdir -p "$HS_JOBS_DIR"
for i in $(seq 1 205); do printf '{}' > "$HS_JOBS_DIR/20200101-0000$(printf %02d $((i % 100)))-r$i-abcd.json"; done
find "$HS_JOBS_DIR" -name '*.json' -exec touch -d '60 days ago' {} +
for i in $(seq 1 5); do touch -d "$((i + 40)) days ago" "$HS_JOBS_DIR/20200101-0000$(printf %02d $((i % 100)))-r$i-abcd.json"; done
$W new --slug fresh --desc d --unit u --source cli --initiator "" >/dev/null
check "retention keeps the newest 200" "200" "$(ls "$HS_JOBS_DIR"/*.json | wc -l)"
export HS_JOBS_DIR="$T/ret2"; mkdir -p "$HS_JOBS_DIR"
for i in $(seq 1 10); do printf '{}' > "$HS_JOBS_DIR/20200101-000000-k$i-abcd.json"; done
find "$HS_JOBS_DIR" -name '*.json' -exec touch -d '60 days ago' {} +
$W new --slug fresh --desc d --unit u --source cli --initiator "" >/dev/null
check "old records within the newest 200 stay" "11" "$(ls "$HS_JOBS_DIR"/*.json | wc -l)"

# hs_job with a stand-in systemd-run
export HS_JOBS_DIR="$T/hj"
mkdir -p "$T/bin"
cat > "$T/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
E=()
while [ $# -gt 0 ]; do
  case "$1" in -E) E+=("$2"); shift 2 ;; --*) shift ;; *) break ;; esac
done
[ -z "${FAKE_SYSTEMD_RUN_FAIL:-}" ] || exit 1
# like the real thing: the unit gets only what -E gives it, not the caller's environment
# Windows python needs a few host variables to start at all; none of them is a HS_ variable
keep=(); for v in SYSTEMROOT WINDIR USERPROFILE LOCALAPPDATA APPDATA TEMP TMP HOME; do [ -z "${!v:-}" ] || keep+=("$v=${!v}"); done
exec env -i "PATH=$PATH" ${keep[@]+"${keep[@]}"} ${E[@]+"${E[@]}"} "$@"
FAKE
chmod +x "$T/bin/systemd-run"
export PATH="$T/bin:$PATH"
run() { bash -c ". '$here/scripts/lib/job.sh'; $1" 2>&1; }
out=$(run 'unit=$(hs_job "my-slug" "a good job" -- bash -c "exit 0"); echo "unit=$unit"')
unit=$(grep -oE 'hs-job-my-slug-[0-9]{6}' <<<"$out" | head -n1)
f=$(ls "$HS_JOBS_DIR"/*-my-slug-*.json 2>/dev/null | head -n1); rid=$(basename "${f:-x}" .json)
check "hs_job writes a record with the unit" "$unit" "$(jf "$rid" unit)"
check "the record ends ok" "ok" "$(jf "$rid" state)"
check "the description is stored" "a good job" "$(jf "$rid" description)"
run 'hs_job bad "a bad job" -- bash -c "exit 3"' >/dev/null
f=$(ls "$HS_JOBS_DIR"/*-bad-*.json 2>/dev/null | head -n1); rid=$(basename "${f:-x}" .json)
check "a failing job ends failed" "failed" "$(jf "$rid" state)"
# the command line and the caller's environment never reach the record
SECRETVAR=hunter2 run 'hs_job sec "only text" -- bash -c "echo hunter2 >/dev/null"' >/dev/null
f=$(ls "$HS_JOBS_DIR"/*-sec-*.json 2>/dev/null | head -n1)
check "the record exists for the secret test" "1" "$([ -n "$f" ] && echo 1 || echo 0)"
check "no command argument in any record" "0" "$(grep -l hunter2 "$HS_JOBS_DIR"/*.json 2>/dev/null | wc -l)"
# the unit writes to the same directory as hs_job even though its environment is cleaned (ended is set by the unit)
check "the unit reached the same directory" "ok" "$(jf "$(basename "$f" .json)" state)"
# systemd-run fails: hs_job returns 1 and the record ends failed
FAKE_SYSTEMD_RUN_FAIL=1 run 'hs_job nostart "never starts" -- true; echo "rc=$?"' >"$T/nostart.out"
check "a failed start returns 1" "1" "$(grep -c 'rc=1' "$T/nostart.out")"
f=$(ls "$HS_JOBS_DIR"/*-nostart-*.json 2>/dev/null | head -n1)
check "a failed start ends the record failed" "failed" "$(jf "$(basename "${f:-x}" .json)" state)"
out=$(run 'hs_job_step 1 2 x; hs_job_progress 1 2 y; echo fine')
check "the helpers are no-ops without HS_JOB_ID" "fine" "$out"

# cancellation (ADR 0004 decisions 3-5)
export HS_JOBS_DIR="$T/cj"
c1=$($W new --slug cj --desc "old" --unit hs-job-cj-100000 --initiator bob); sleep 1
c2=$($W new --slug cj --desc "new" --unit hs-job-cj-100000 --initiator bob); sleep 1
c3=$($W new --slug cj --desc "done" --unit hs-job-cj-100000 --initiator bob)
$W run "$c1"; $W run "$c2"; $W run "$c3"; $W finish "$c3" 0
check "find-unit picks the newest running record" "$c2" "$($W find-unit hs-job-cj-100000)"
check "find-unit accepts the .service name" "$c2" "$($W find-unit hs-job-cj-100000.service)"
$W find-unit hs-nothing 2>"$T/fu.err"; rc=$?
check "find-unit without a record exits 1" "1" "$rc"
check "find-unit says it in one line" "1" "$(wc -l <"$T/fu.err" | tr -d ' ')"
$W cancel "$c2" --by alice --safe no
check "cancel sets cancelled" "cancelled" "$(jf "$c2" state)"
check "cancel sets ended" "1" "$(jf "$c2" ended | grep -c '^20')"
check "cancel stores who" "alice" "$(jf "$c2" cancel.requested_by)"
check "cancel stores safe false" "False" "$(jf "$c2" cancel.safe)"
check "cancel stores the time" "1" "$(jf "$c2" cancel.at | grep -c '^20')"
check "cancel has no error" "null" "$(jf "$c2" error)"
check "find-unit now picks the older running record" "$c1" "$($W find-unit hs-job-cj-100000)"
before=$(cat "$HS_JOBS_DIR/$c3.json")
$W cancel "$c3" --by alice --safe yes 2>"$T/c.err"; rc=$?
check "cancel of an ok record exits 1" "1" "$rc"
check "cancel of an ok record changes nothing" "$before" "$(cat "$HS_JOBS_DIR/$c3.json")"
check "the refusal is one line" "1" "$(wc -l <"$T/c.err" | tr -d ' ')"
$W cancel "$c1" --safe yes
check "an empty --by is null" "null" "$(jf "$c1" cancel.requested_by)"
check "cancel stores safe true" "True" "$(jf "$c1" cancel.safe)"
ended=$(jf "$c2" ended)
$W finish "$c2" 143
check "finish after cancel keeps cancelled" "cancelled" "$(jf "$c2" state)"
check "finish after cancel stores exit" "143" "$(jf "$c2" exit)"
check "finish after cancel keeps cancel" "alice" "$(jf "$c2" cancel.requested_by)"
check "finish after cancel keeps ended" "$ended" "$(jf "$c2" ended)"
check "cancelled exits 0 for a cancelled record" "0" "$($W cancelled "$c2"; echo $?)"
check "cancelled exits 1 for an ok record" "1" "$($W cancelled "$c3"; echo $?)"
cx=$($W new --slug cj --desc "cx" --unit hs-job-cj-200000); $W run "$cx"
keep=(); for v in SYSTEMROOT WINDIR USERPROFILE LOCALAPPDATA APPDATA TEMP TMP HOME PATH; do [ -z "${!v:-}" ] || keep+=("$v=${!v}"); done
hjc() { env -i ${keep[@]+"${keep[@]}"} "$@" bash -c ". '$here/scripts/lib/job.sh'; hs_job_cancelled; echo \$?"; }
check "hs_job_cancelled is 1 without HS_JOB_ID" "1" "$(hjc HS_JOBS_DIR="$HS_JOBS_DIR")"
check "hs_job_cancelled is 1 for a running job" "1" "$(hjc HS_JOBS_DIR="$HS_JOBS_DIR" HS_JOB_ID="$cx")"
$W cancel "$cx" --by x --safe yes
check "hs_job_cancelled is 0 for a cancelled job" "0" "$(hjc HS_JOBS_DIR="$HS_JOBS_DIR" HS_JOB_ID="$cx")"
# ADR 0038 JR18: a stop request leaves the state; the job ends cancelled once it has stopped
rq=$($W new --slug cj --desc "rq" --unit hs-job-cj-300000); $W run "$rq"
check "hs_job_cancelled is 1 for a running job without a request" "1" "$(hjc HS_JOBS_DIR="$HS_JOBS_DIR" HS_JOB_ID="$rq")"
$W request-cancel "$rq" --by alice --safe no
check "request-cancel keeps running" "running null" "$(jf "$rq" state) $(jf "$rq" ended)"
check "request-cancel stores who and safe" "alice False" "$(jf "$rq" cancel.requested_by) $(jf "$rq" cancel.safe)"
check "cancelled exits 0 for a request" "0" "$($W cancelled "$rq"; echo $?)"
check "hs_job_cancelled is 0 for a running job with a request" "0" "$(hjc HS_JOBS_DIR="$HS_JOBS_DIR" HS_JOB_ID="$rq")"
at=$(jf "$rq" cancel.at); sleep 1
$W request-cancel "$rq" --by bob --safe yes
check "a second request keeps the first" "alice $at" "$(jf "$rq" cancel.requested_by) $(jf "$rq" cancel.at)"
$W finish "$rq" 143
check "finish 143 after a request ends cancelled" "cancelled 143 null alice" "$(jf "$rq" state) $(jf "$rq" exit) $(jf "$rq" error) $(jf "$rq" cancel.requested_by)"
$W request-cancel "$rq" --by bob --safe yes 2>"$T/rq.err"; rc=$?
check "request-cancel of an ended job exits 1" "1 job already finished" "$rc $(sed 's/^[a-z-]*: //' "$T/rq.err")"
r0=$($W new --slug cj --desc "r0" --unit hs-job-cj-300010); $W run "$r0"; $W request-cancel "$r0" --by alice --safe yes; $W finish "$r0" 0
check "finish 0 after a request ends cancelled" "cancelled 0" "$(jf "$r0" state) $(jf "$r0" exit)"
st=$($W new --slug cj --desc "st" --unit hs-job-cj-300020); $W run "$st"
check "stopped on a running job prints cancelled" "cancelled" "$($W stopped "$st")"
check "stopped writes a request of nobody, not safe" "cancelled null False" "$(jf "$st" state) $(jf "$st" cancel.requested_by) $(jf "$st" cancel.safe)"
check "stopped on an ended job prints nothing" "" "$($W stopped "$st")"
check "stopped on an ended job exits 0" "0" "$($W stopped "$st" >/dev/null; echo $?)"
uq=$($W new --slug cj --desc "uq" --unit hs-job-cj-300030); $W run "$uq"; $W request-cancel "$uq" --by alice --safe yes; $W uncancel "$uq"
check "uncancel takes a request back" "running null" "$(jf "$uq" state) $(jf "$uq" cancel)"

# an older binary (no `job-record`) must not swallow the records: hs_job falls back to Python
mkdir -p "$T/oldbin"
printf '#!/usr/bin/env bash
echo "hobnix: unknown subcommand: job-record" >&2
exit 1
' > "$T/oldbin/hobnix"; chmod +x "$T/oldbin/hobnix"
export HS_JOBS_DIR="$T/old"
HOBNIX_BIN="$T/oldbin/hobnix" run 'hs_job oldbin "old binary job" -- bash -c "exit 0"' >/dev/null
f=$(ls "$HS_JOBS_DIR"/*-oldbin-*.json 2>/dev/null | head -n1); rid=$(basename "${f:-x}" .json)
check "an old binary falls back to the Python writer" "ok" "$(jf "$rid" state)"

# events (docs/adr/0005-events.md rule 9): hs_job_record writes job.<state> after the record changed; finish after a cancel adds none
export HS_EVENT_NOROOT=1 HS_STATE_DB="$T/ev.db" HS_JOB_RECORD=python HS_JOBS_DIR="$T/jobs"
hr() { bash -c ". '$here/scripts/lib/job.sh'; hs_job_record \"\$@\"" _ "$@"; }
evs() { python3 "$here/scripts/state-db.py" event-list 50 2>/dev/null; }
eid=$(hr new --slug ev --desc "event job" --unit hs-job-ev-1 --source cli)
hr run "$eid"; hr finish "$eid" 0
check "queued, running and ok are emitted with the id as subject" "3" "$(evs | grep -c "$eid")"
check "job.queued" "1" "$(evs | grep "$eid" | grep -c 'job.queued')"
check "job.ok" "1" "$(evs | grep "$eid" | grep -c 'job.ok')"
fid=$(hr new --slug evf --desc "bad job" --unit hs-job-evf-1 --source cli); hr run "$fid"; hr finish "$fid" 7
check "job.failed is emitted" "1" "$(evs | grep "$fid" | grep -c 'job.failed')"
hr finish "$fid" 1
check "a second finish emits nothing" "1" "$(evs | grep "$fid" | grep -c 'job.failed')"
cid=$(hr new --slug evc --desc "stopped job" --unit hs-job-evc-1 --source cli); hr run "$cid"
hr cancel "$cid" --by alice --safe yes; hr finish "$cid" 143
check "finish after cancel keeps cancelled" "cancelled" "$(jf "$cid" state)"
check "finish after cancel emits no event" "0" "$(evs | grep "$cid" | grep -c 'job.failed')"
hr uncancel "$cid" 2>/dev/null; check "uncancel on a finished cancel is refused" "cancelled" "$(jf "$cid" state)"
uid=$(hr new --slug evu --desc "kept job" --unit hs-job-evu-1 --source cli); hr run "$uid"
hr cancel "$uid" --by alice --safe yes; hr uncancel "$uid"
check "uncancel puts running back" "running" "$(jf "$uid" state)"
check "uncancel clears the cancel block and ended" "null null" "$(jf "$uid" cancel) $(jf "$uid" ended)"
qid=$(hr new --slug evq --desc "asked job" --unit hs-job-evq-1 --source cli); hr run "$qid"
hr request-cancel "$qid" --by alice --safe yes; hr finish "$qid" 143
check "finish after a request emits job.cancelled once" "1 0" "$(evs | grep "$qid" | grep -c 'job.cancelled') $(evs | grep "$qid" | grep -c 'job.failed')"
# ADR 0018: parent, kind, waiting; state waiting; job.waiting / job.resumed
check "a plain job has no parent, kind or waiting" "null null null" "$(jf "$id" parent) $(jf "$id" kind) $(jf "$id" waiting)"
oid=$(hr new --slug orch --desc "orchestrator" --unit hs-job-orch-1 --source web --initiator alice --kind orchestration); hr run "$oid"
sid=$(hr new --slug orch-run --desc "step" --unit hs-job-orch-run-1 --source web --parent "$oid" --kind step)
check "parent is stored" "$oid" "$(jf "$sid" parent)"
check "kind is stored" "step orchestration" "$(jf "$sid" kind) $(jf "$oid" kind)"
check "version stays 1" "1" "$(jf "$sid" version)"
$W new --slug x --desc d --kind bogus >/dev/null 2>&1; check "a bad kind is refused" "1" "$?"
$W new --slug x --desc d --parent nope >/dev/null 2>&1; check "a bad parent id is refused" "1" "$?"
hr wait "$oid" --seq 1 --key ADDRESS --label "Address of the app" --kind text --default 10.0.0.5 --pattern '^[0-9.]+$' --attempt 2 --error "Not free"
check "wait sets waiting" "waiting" "$(jf "$oid" state)"
check "the question is in the record" "1 ADDRESS Address of the app text 10.0.0.5 2 Not free" "$(for f in seq key label kind default attempt error; do printf '%s ' "$(jf "$oid" waiting.$f)"; done | sed 's/ $//')"
check "the events: waiting names key and kind, nothing else" '{"key":"ADDRESS","kind":"text"}' "$(evs | grep "$oid" | grep job.waiting | grep -o '{"key[^}]*}' | head -n1)"
check "job.waiting does not carry the label" "0" "$(evs | grep "$oid" | grep job.waiting | grep -c 'Address of')"
hr wait "$oid" --seq 2 --key PASSWORD --label Password --kind secret --default hunter2 --choices ""
check "a secret has no default in the record" "null" "$(jf "$oid" waiting.default)"
check "the secret value is nowhere in the record" "0" "$(grep -c hunter2 "$HS_JOBS_DIR/$oid.json")"
hr wait "$oid" --seq 3 --key MODE --label Mode --kind choice --choices fast,safe
check "choices are a list" "['fast', 'safe']" "$(jf "$oid" waiting.choices)"
$W wait "$oid" --seq 4 --key K --label L --kind bogus 2>/dev/null; check "a bad question kind is refused" "1" "$?"
$W wait "$sid" --seq 1 --key K --label L --kind text 2>/dev/null; check "a queued job cannot wait" "1" "$?"
check "find-unit finds a waiting job" "$oid" "$($W find-unit hs-job-orch-1)"
hr resume "$oid"
check "resume sets running and clears waiting" "running null" "$(jf "$oid" state) $(jf "$oid" waiting)"
check "job.resumed is emitted" "1" "$(evs | grep "$oid" | grep -c job.resumed)"
$W resume "$oid" 2>/dev/null; check "resume on a running job is refused" "1" "$?"
hr wait "$oid" --seq 5 --key K --label L --kind text
hr cancel "$oid" --by alice --safe yes
check "cancel works from waiting" "cancelled null" "$(jf "$oid" state) $(jf "$oid" waiting)"
wid=$(hr new --slug w --desc w --unit hs-job-w-1 --source cli); hr run "$wid"; hr wait "$wid" --seq 1 --key K --label L --kind text
hr finish "$wid" 0
check "finish from waiting ends the job and clears waiting" "ok null" "$(jf "$wid" state) $(jf "$wid" waiting)"
check "finish from waiting emits the event once" "1" "$(evs | grep "$wid" | grep -c 'job.ok')"
# retention: an old waiting record is kept past the limit, an old finished one is removed
RT=$(mktemp -d)
grep -q '^KEEP_COUNT' "$here/scripts/job-record.py" || echo "ok:   retention check skipped (not the Python writer; the Rust unit test covers it)"
grep -q '^KEEP_COUNT' "$here/scripts/job-record.py" && HS_JOBS_DIR=$RT python3 - "$here" <<'PY'
import importlib.util, json, os, sys, time
spec = importlib.util.spec_from_file_location("jr", sys.argv[1] + "/scripts/job-record.py"); jr = importlib.util.module_from_spec(spec); spec.loader.exec_module(jr)
jr.KEEP_COUNT = 1
d = os.environ["HS_JOBS_DIR"]
old = time.time() - 40 * 86400
for i, (name, state) in enumerate((("20200101-000000-keep-aaaa", "ok"), ("20200101-000001-wait-aaaa", "waiting"), ("20200101-000002-done-aaaa", "ok"))):
    json.dump({"id": name, "state": state}, open("%s/%s.json" % (d, name), "w"))
    os.utime("%s/%s.json" % (d, name), (old - i, old - i))
jr.retention()
PY
grep -q '^KEEP_COUNT' "$here/scripts/job-record.py" && check "retention spares an active (waiting) record and removes an old finished one" "keep wait" "$(ls "$RT" | sed -E 's/^[0-9]{8}-[0-9]{6}-([a-z]+)-.*/\1/' | tr '\n' ' ' | sed 's/ $//')"
rm -rf "$RT"
# equal ids (#1462): a new record never replaces one; new takes another id and gives up after ID_TRIES; no temporary file stays
CL=$(mktemp -d)
grep -q '^KEEP_COUNT' "$here/scripts/job-record.py" || echo "ok:   equal id checks skipped (not the Python writer; the Rust unit tests cover it)"
grep -q '^KEEP_COUNT' "$here/scripts/job-record.py" && check "equal ids: another id, the first record unchanged, a limit, no temporary file" \
  "second-bbbb unchanged 0644 refused after 10: FileExistsError files aaaa bbbb leftover kept" "$(HS_JOBS_DIR=$CL python3 - "$here" <<'PY'
import argparse, contextlib, importlib.util, io, os, sys
spec = importlib.util.spec_from_file_location("jr", sys.argv[1] + "/scripts/job-record.py"); jr = importlib.util.module_from_spec(spec); spec.loader.exec_module(jr)
d = os.environ["HS_JOBS_DIR"]
first, second = "20240101-120000-x-aaaa", "20240101-120000-x-bbbb"
def new(description, ids):
    order = iter(ids)
    jr.new_id = lambda queued, slug: next(order)   # the id source, forced
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        jr.cmd_new(argparse.Namespace(slug="x", desc=description, unit="", source="cli", initiator="", parent="", kind=""))
    return out.getvalue().strip()
def content(job_id):
    with open("%s/%s.json" % (d, job_id), "rb") as f:
        return f.read()
new("one", [first])
before = content(first)
got = new("two", [first, second])
print("second-" + got[-4:] if jr.load(got)["description"] == "two" else "wrong", end=" ")
print("unchanged" if content(first) == before else "replaced", end=" ")
print("%04o" % (os.stat("%s/%s.json" % (d, got)).st_mode & 0o777), end=" ")
try:
    new("three", [first] * jr.ID_TRIES)
except jr.Fail as e:
    print("refused after %d: %s" % (jr.ID_TRIES, type(e.__cause__).__name__) if str(e).endswith("no free job id in 10 tries") else str(e), end=" ")
print("files", " ".join(sorted(n.replace(".json", "")[-4:] for n in os.listdir(d))), end=" ")
# a temporary file that is there already (a crash left it) is neither truncated nor removed
leftover = "%s/20240101-120000-x-cccc.json.%d.new.tmp" % (d, os.getpid())
with open(leftover, "w") as f:
    f.write("not ours")
new("four", ["20240101-120000-x-cccc", "20240101-120000-x-dddd"])
with open(leftover) as f:
    print("leftover kept" if f.read() == "not ours" else "leftover changed")
PY
)"
rm -rf "$CL"
BAD_EV=$(HS_STATE_DB=/nonexistent/x/ev.db hr new --slug evb --desc "no log" --unit hs-job-evb-1 --source cli >/dev/null; echo "rc=$?")
check "an unwritable event log changes nothing for the job" "1" "$(grep -c 'rc=0' <<<"$BAD_EV")"

# skipped (the same work was already running): ends at once as skipped, exit 0, no error; a later finish keeps it
sid=$($W new --slug backup-now --desc "hs backup now" --unit hs-job-backup-now-1 --source cli)
$W run "$sid" >/dev/null
$W skip "$sid" "Already running" >/dev/null
check "skip: state skipped" "skipped" "$(jf "$sid" state)"
check "skip: exit 0" "0" "$(jf "$sid" exit)"
check "skip: the message is the result" "Already running" "$(jf "$sid" result.message)"
$W finish "$sid" 0 >/dev/null
check "finish keeps skipped" "skipped" "$(jf "$sid" state)"
check "skip of an ended job is refused" "1" "$($W skip "$sid" x >/dev/null 2>&1; echo $?)"


exit "$fail"

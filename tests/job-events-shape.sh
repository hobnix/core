#!/usr/bin/env bash
# The job.* rows of lib/job.sh against tests/fixtures/job-events.tsv (#1565): the core runner (rust/hobnix-core/src/runner/events.rs)
# builds its rows from the same file, so a change of kind, text or payload on either side fails one of the two tests. The job monitor of
# hobnixd (#1341) builds the `interrupted` row of reconcile from it too. python3 only, no root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en
export HS_EVENT_NOROOT=1 HS_STATE_DB="$WORK/ev.db" HS_JOB_RECORD=python HS_JOB_NOBUMP=1 HS_JOBS_DIR="$WORK/jobs" HS_STATE_DIR="$WORK/state"
mkdir -p "$HS_JOBS_DIR" "$HS_STATE_DIR"
hr() { bash -c '. "$1/lib/job.sh"; shift; hs_job_record "$@"' _ "$SCRIPTS" "$@"; }
new() { hr new --slug "$1" --desc "shape $1" --unit "hs-job-$1-1" --source cli; }

echo "-- the rows of each transition"
export HS_JOB_KEY="ct web stop"
done_id=$(new ok); hr run "$done_id"; hr finish "$done_id" 0
failed_id=$(new failed); hr run "$failed_id"; hr finish "$failed_id" 1
skipped_id=$(new skipped); hr skip "$skipped_id" "Already running"
cancelled_id=$(new cancelled); hr run "$cancelled_id"
hr request-cancel "$cancelled_id" --by alice --safe yes; hr finish "$cancelled_id" 0
unset HS_JOB_KEY
plain_id=$(new plain); hr run "$plain_id"

# reconcile through a stand-in for the Rust writer: only it ends a cut-off core start failed (jobs/reconcile.rs); the other record is
# interrupted, with the description of the fixture's job
cut=20261204-100000-cut-abcd lost=20261204-100000-lost-abcd
cat > "$WORK/hobnix" <<FIXTURE
#!/usr/bin/env bash
case "\$2" in
  --probe) exit 0 ;;
  reconcile) printf '%s\tcut\tcut start\n%s\tlost\tshape interrupted\n' "$cut" "$lost" ;;
  get) if [ "\$3" = "$cut" ]; then printf '{"state": "failed"}\n'; else printf '{"state": "interrupted"}\n'; fi ;;
esac
FIXTURE
chmod +x "$WORK/hobnix"
HOBNIX_BIN="$WORK/hobnix" HS_JOB_RECORD=rust hr reconcile >/dev/null

# row <transition> <job id> <kind>: the transition with that job's row of that kind, as the fixture has it
row() {
  python3 "$SCRIPTS/state-db.py" event-list 100 --source job 2>/dev/null |
    awk -F'\t' -v t="$1" -v id="$2" -v k="$3" '$5 == id && ($3 "." $4 == k || $4 == k) { print t "\t" k "\t" $7 "\t" $8 }'
}
{
  row queued "$done_id" job.queued
  row running "$done_id" job.running
  row running-no-key "$plain_id" job.running
  row ok "$done_id" job.ok
  row failed "$failed_id" job.failed
  row skipped "$skipped_id" job.skipped
  row cancelled "$cancelled_id" job.cancelled
  row interrupted "$lost" job.interrupted
} > "$WORK/rows.tsv"
grep -v '^#' "$ROOT/tests/fixtures/job-events.tsv" > "$WORK/want.tsv"
if diff "$WORK/want.tsv" "$WORK/rows.tsv" > "$WORK/diff.txt"; then
  pass "lib/job.sh writes the rows of the fixture"
else
  fail "lib/job.sh and the fixture differ: $(tr '\n' ' ' < "$WORK/diff.txt")"
fi
check_eq "one row per transition" 8 "$(wc -l < "$WORK/rows.tsv" | tr -d ' ')"

echo "-- reconcile: the event follows the state the record got"
reconciled() {
  python3 "$SCRIPTS/state-db.py" event-list 100 --source job 2>/dev/null |
    awk -F'\t' -v id="$1" '$5 == id { print $3 "." $4 "\t" $7 "\t" $8 }'
}
check_eq "a cut-off start: job.failed without an exit" "$(printf 'job.failed\tjob could not be started\t-')" "$(reconciled "$cut")"
check_eq "a job the restart cut off: job.interrupted" "$(printf 'job.interrupted\tshape interrupted did not finish\t-')" "$(reconciled "$lost")"

finish

#!/usr/bin/env bash
# ADR 0038 JR4, N5: the details file of a core job, <id>.details (mode 0600) beside its record, is left alone by the writers of the jobs
# directory, those of tag v0.14.1 and those of this tree: every word of job-record (Python and the Rust binary), the listing
# (job-records.py), a stop (jobs-change.sh), hs_job_record finish with a .code file (scripts/lib/job.sh), and retention, which removes it
# with an old finished record and keeps it with a waiting one. The record key a core job adds, `cancel` inside `step` (JR18), is kept
# by every word of job-record but `step` (which writes a new one) and `new`. The binaries: HOBNIX_BIN (this tree; else rust/target/debug|release/hobnix)
# and HOBNIX_OLD_BIN (built from tag v0.14.1; CI does it). A writer without its binary says skip; off Linux the test is skipped (77).
set -Eeuo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
[ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (stat -c, install, flock)"; exit 77; }
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  for candidate in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do
    if [ -x "$candidate" ]; then bin=$candidate; break; fi
  done
fi
old_bin=${HOBNIX_OLD_BIN:-}
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_LOG HS_CALLER HS_GUIDED_TTY HS_JOBS_DIR HS_JOB_RECORD HOBNIX_BIN
export HS_JOB_RATE=0 HS_LANG=en HS_PLAIN=1 HS_JOB_NOBUMP=1

old=$WORK/old; mkdir -p "$old"
if ! git -C "$root" rev-parse -q --verify refs/tags/v0.14.1 >/dev/null; then
  fail "tag v0.14.1 missing (git fetch origin tag v0.14.1)"
  finish || exit 1
fi
git -C "$root" archive v0.14.1 scripts | tar -x -C "$old"
# a setup command that fails stops the test (set -e): say where
trap 'fail "stopped at line $LINENO: $BASH_COMMAND"' ERR

cat > "$WORK/systemctl" <<'FAKE'
#!/usr/bin/env bash
# fake systemctl: no unit is alive, a stop works
case "$1" in is-active) echo inactive; exit 3 ;; *) exit 0 ;; esac
FAKE
cat > "$WORK/jobs" <<'FAKE'
#!/usr/bin/env bash
# fake jobs.sh: every unit runs
case "$1" in --show) printf 'unit\t%s\ndescription\tA job\nstate\trunning\n' "$2" ;; esac
FAKE
cat > "$WORK/old-finish" <<'OLD'
# old-finish <tree> <id>: hs_job_record finish <id> 1 of that tree's scripts/lib/job.sh
. "$1/scripts/lib/job.sh"
hs_job_record finish "$2" 1
OLD
chmod +x "$WORK/systemctl" "$WORK/jobs"
echo "250.5 100.0" > "$WORK/uptime"
export HS_SYSTEMCTL=$WORK/systemctl HS_UPTIME_FILE=$WORK/uptime HS_JOBS=$WORK/jobs

rec_old_python() { python3 "$old/scripts/job-record.py" "$@"; }
rec_new_python() { python3 "$root/scripts/job-record.py" "$@"; }
rec_new_rust() { "$bin" job-record "$@"; }
rec_old_rust() { "$old_bin" job-record "$@"; }
rec() {   # rec <writer> args...: one word of the writer, in the jobs directory $jobs
  local writer=$1; shift
  HS_JOBS_DIR=$jobs "rec_${writer//-/_}" "$@"
}
shell_as() {   # shell_as <writer> command...: a shell script whose hs_job_record writes with this writer
  local writer=$1; shift
  case $writer in
    *-python) HS_JOB_RECORD=python HS_JOBS_DIR=$jobs "$@" ;;
    new-rust) HOBNIX_BIN=$bin HS_JOBS_DIR=$jobs "$@" ;;
    old-rust) HOBNIX_BIN=$old_bin HS_JOBS_DIR=$jobs "$@" ;;
  esac
}
tree_of() { if [ "$1" = old ]; then echo "$old"; else echo "$root"; fi; }

fingerprint() { stat -c '%a %u %g %s %Y' "$1" && sha256sum < "$1"; }
declare -A PRINTS
add_details() {   # add_details <id>: a details file as a core job has it, remembered with its fingerprint
  local file=$jobs/$1.details
  printf '{"version":1,"x":"keep"}\n' | install -m 600 /dev/stdin "$file"
  PRINTS[$file]=$(fingerprint "$file")
}
kept_all() {   # kept_all <label>: every details file made so far is as it was
  local file changed=""
  for file in "${!PRINTS[@]}"; do
    [ "$(fingerprint "$file" 2>/dev/null || true)" = "${PRINTS[$file]}" ] || changed="$changed ${file##*/}"
  done
  if [ -z "$changed" ]; then pass "$1 leaves the details file"; else fail "$1 changed:$changed"; fi
}
word() {   # word <writer> <label> args...: a word that must work and leave every details file alone
  local writer=$1 label=$2 rc=0; shift 2
  rec "$writer" "$@" > "$WORK/out" 2> "$WORK/err" || rc=$?
  [ "$rc" -eq 0 ] || fail "$writer: $label exits $rc: $(tail -n 1 "$WORK/err")"
  kept_all "$writer: $label"
}
new_job() {   # new_job <writer> <unit>: prints the id of a new job
  rec "$1" new --slug keep --desc "keep it" --unit "$2" --source cli
}
state_is() { grep -q "\"state\": \"$2\"" "$jobs/$1.json"; }

the_words() {   # every word of job-record on jobs that have a details file
  local writer=$1 id skipped gone
  id=$(new_job "$writer" hs-job-keep-1); add_details "$id"
  word "$writer" run run "$id"
  word "$writer" step step "$id" 1 3 first
  word "$writer" progress progress "$id" 5 10 files
  word "$writer" wait wait "$id" --seq 1 --key K --label L --kind text
  word "$writer" resume resume "$id"
  word "$writer" find-unit find-unit hs-job-keep-1
  word "$writer" key key "$id" "apps remove x"
  word "$writer" result result "$id" --json '{"a": "1"}'
  word "$writer" cancel cancel "$id" --by bob --safe yes
  word "$writer" uncancel uncancel "$id"
  word "$writer" "finish 0" finish "$id" 0
  word "$writer" error error "$id" --category input_timeout --message "no answer"
  word "$writer" get get "$id"
  skipped=$(new_job "$writer" hs-job-keep-2); add_details "$skipped"
  word "$writer" skip skip "$skipped" "Already running"
  gone=$(new_job "$writer" hs-job-gone-1)
  rec "$writer" run "$gone" >/dev/null
  sed -i -E 's/"(queued|started)": "[^"]*"/"\1": "2000-01-01T00:00:00Z"/' "$jobs/$gone.json"
  add_details "$gone"
  word "$writer" reconcile reconcile
  if state_is "$gone" interrupted; then pass "$writer: reconcile marked the job"; else fail "$writer: reconcile did not mark the job"; fi
  MADE="$id $skipped $gone"
}

the_listing() {   # job-records.py of both trees, as `hs sys jobs records` calls it
  local writer=$1 tree out want
  want=$(tr ' ' '\n' <<<"$MADE" | sort | paste -sd' ')
  for tree in old new; do
    out=$(HS_JOBS_DIR=$jobs python3 "$(tree_of "$tree")/scripts/job-records.py" 2>&1) || true
    check_eq "$writer: $tree job-records.py lists the jobs made" "$want" "$(cut -f1 <<<"$out" | sort | paste -sd' ')"
    if grep -q details <<<"$out"; then fail "$writer: $tree job-records.py shows a details file"; else pass "$writer: $tree job-records.py shows no details file"; fi
    kept_all "$writer: $tree job-records.py"
  done
}

the_stop() {   # jobs-change.sh of both trees stops a running job
  local writer=$1 tree id rc
  for tree in old new; do
    id=$(new_job "$writer" "hs-job-stop-$tree-1")
    rec "$writer" run "$id" >/dev/null; add_details "$id"
    rc=0; shell_as "$writer" bash "$(tree_of "$tree")/scripts/jobs-change.sh" start stop "hs-job-stop-$tree-1" > /dev/null 2>&1 < /dev/null || rc=$?
    if [ "$tree" = old ]; then
      check_eq "$writer: $tree jobs-change.sh stop exits 0" 0 "$rc"
      if state_is "$id" cancelled; then pass "$writer: $tree stop cancelled the job"; else fail "$writer: $tree stop did not cancel the job"; fi
    else   # #1339 step 7: a record with details is a core job, stopped by `hobnix job stop`, which refuses details it cannot read
      check_eq "$writer: $tree jobs-change.sh stop of a core job with unreadable details is refused" 1 "$rc"
      if state_is "$id" running; then pass "$writer: $tree a refused stop leaves the job running"; else fail "$writer: $tree a refused stop changed the job"; fi
    fi
    kept_all "$writer: $tree jobs-change.sh stop"
  done
}

the_finish_with_a_code() {   # hs_job_record finish of v0.14.1 removes <id>.code, nothing else
  local writer=$1 id rc=0
  id=$(new_job "$writer" hs-job-code-1)
  rec "$writer" run "$id" >/dev/null; add_details "$id"
  echo disk.busy > "$jobs/$id.code"
  shell_as "$writer" bash "$WORK/old-finish" "$old" "$id" > /dev/null 2>&1 || rc=$?
  check_eq "$writer: old hs_job_record finish 1 exits 0" 0 "$rc"
  if [ -e "$jobs/$id.code" ]; then fail "$writer: old finish left $id.code"; else pass "$writer: old finish removed $id.code"; fi
  kept_all "$writer: old hs_job_record finish"
}

classed_job() {   # classed_job <writer> <unit>: prints the id of a running job at step 1 of 3 whose step has the class `now`
  local id
  id=$(new_job "$1" "$2")
  rec "$1" run "$id" >/dev/null
  rec "$1" step "$id" 1 3 first >/dev/null
  python3 - "$jobs/$id.json" <<'PY'
import json, sys
with open(sys.argv[1]) as f:
    record = json.load(f)
record["step"]["cancel"] = "now"
with open(sys.argv[1], "w") as f:
    json.dump(record, f, indent=2)
PY
  echo "$id"
}

class_kept() {   # class_kept <writer> <id> <label> args...: the word works and the class of the step stays
  local writer=$1 id=$2 label=$3 rc=0; shift 3
  rec "$writer" "$@" > "$WORK/out" 2> "$WORK/err" || rc=$?
  [ "$rc" -eq 0 ] || fail "$writer: $label exits $rc: $(tail -n 1 "$WORK/err")"
  if grep -q '"cancel": "now"' "$jobs/$id.json"; then pass "$writer: $label keeps the class of the step"
  else fail "$writer: $label lost the class of the step"; fi
}

the_step_class() {   # ADR 0038 JR18: a core job keeps the cancel class of its step as `cancel` inside `step`; every word but step keeps it
  local writer=$1 id skipped
  id=$(classed_job "$writer" hs-job-class-1)
  class_kept "$writer" "$id" run run "$id"
  class_kept "$writer" "$id" progress progress "$id" 5 10 files
  class_kept "$writer" "$id" wait wait "$id" --seq 1 --key K --label L --kind text
  class_kept "$writer" "$id" resume resume "$id"
  class_kept "$writer" "$id" find-unit find-unit hs-job-class-1
  class_kept "$writer" "$id" key key "$id" "apps remove x"
  class_kept "$writer" "$id" result result "$id" --json '{"a": "1"}'
  class_kept "$writer" "$id" cancel cancel "$id" --by bob --safe yes
  class_kept "$writer" "$id" uncancel uncancel "$id"
  class_kept "$writer" "$id" "finish 0" finish "$id" 0
  class_kept "$writer" "$id" error error "$id" --category input_timeout --message "no answer"
  class_kept "$writer" "$id" get get "$id"
  class_kept "$writer" "$id" reconcile reconcile
  skipped=$(classed_job "$writer" hs-job-class-2)
  class_kept "$writer" "$skipped" skip skip "$skipped" "Already running"
}

the_retention() {   # an old finished record goes with its details file, an old waiting one keeps it
  local writer=$1 ended waiting number want
  jobs=$WORK/$writer/retention; mkdir -p "$jobs"
  ended=$(new_job "$writer" hs-job-done-1)
  rec "$writer" run "$ended" >/dev/null; rec "$writer" finish "$ended" 0 >/dev/null
  waiting=$(new_job "$writer" hs-job-wait-1)
  rec "$writer" run "$waiting" >/dev/null
  rec "$writer" wait "$waiting" --seq 1 --key K --label L --kind text >/dev/null
  printf '{"version":1,"x":"keep"}\n' | install -m 600 /dev/stdin "$jobs/$ended.details"
  printf '{"version":1,"x":"keep"}\n' | install -m 600 /dev/stdin "$jobs/$waiting.details"
  touch -d '40 days ago' "$jobs/$ended.json" "$jobs/$waiting.json" "$jobs/$ended.details" "$jobs/$waiting.details"
  want=$(fingerprint "$jobs/$waiting.details")
  for number in $(seq -w 0 199); do printf '{"state": "ok"}\n' > "$jobs/20240101-000000-fresh$number-abcd.json"; done
  new_job "$writer" hs-job-next-1 > /dev/null
  if [ -e "$jobs/$ended.json" ] || [ -e "$jobs/$ended.details" ]; then fail "$writer: retention kept an old finished job or its details"
  else pass "$writer: retention removed an old finished job with its details file"; fi
  check_eq "$writer: retention keeps the details file of a waiting job" "$want" "$(fingerprint "$jobs/$waiting.details" 2>/dev/null || true)"
}

check_writer() {
  local writer=$1
  jobs=$WORK/$writer/jobs; mkdir -p "$jobs"
  PRINTS=()
  the_words "$writer"
  the_listing "$writer"
  the_stop "$writer"
  the_finish_with_a_code "$writer"
  the_step_class "$writer"
  the_retention "$writer"
}

for writer in old-python new-python new-rust old-rust; do
  echo "-- $writer"
  case $writer in
    new-rust) if [ -z "$bin" ] || [ ! -x "$bin" ]; then echo "  skip  new-rust: no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; continue; fi ;;
    old-rust) if [ -z "$old_bin" ]; then echo "  skip  old-rust: HOBNIX_OLD_BIN not set"; continue; fi ;;
  esac
  check_writer "$writer"
done
trap - ERR
finish

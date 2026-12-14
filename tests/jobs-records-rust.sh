#!/usr/bin/env bash
# hobnix job-records (the Rust list of ADR 0043 S2) gives the same lines and exit codes as scripts/job-records.py for the record files, and with
# the setting historyStore = history it also lists, and `job-record get` also returns, a job that has only a row in history.db. The binary:
# HOBNIX_BIN, else rust/target/debug|release/hobnix; without one the test is skipped. No root. Where nix is there it runs in
# scripts/dev/rust-shell.nix (a binary that was built with an older SQLite of the system refuses to write).
if [ -z "${CI:-}${HOBNIX_RUST_SHELL:-}" ] && [ "$(uname -s)" = Linux ] && command -v nix-shell >/dev/null; then
  exec nix-shell "$(dirname "$0")/../scripts/dev/rust-shell.nix" --run "$(printf 'exec bash %q' "$0")"
fi
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
command -v python3 >/dev/null || { echo "python3 missing: skipped"; exit 0; }
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ] && [ "$(uname -s)" = Linux ]; then
  for b in "$ROOT/rust/target/debug/hobnix" "$ROOT/rust/target/release/hobnix"; do [ -x "$b" ] && { bin=$b; break; }; done
fi
[ -x "$bin" ] || { echo "no hobnix binary: skipped"; exit 0; }
export HS_PLAIN=1 HS_LANG=en HS_CALLER=test HS_JOB_RATE=0
export HS_JOBS_DIR=$WORK/jobs HS_STATE_DIR=$WORK/state
unset HS_STATE_DB HS_HISTORY_DB HS_SETTINGS_DIR
mkdir -p "$WORK/state/settings"
W="python3 $SCRIPTS/job-record.py"
PY="python3 $SCRIPTS/job-records.py"
RS="$bin job-records"

echo "-- no folder yet"
check_eq "both give nothing" "$($PY; echo rc=$?)" "$($RS; echo rc=$?)"

a=$($W new --slug alpha --desc "first job" --unit hs-job-alpha-1)
sleep 1
b=$($W new --slug beta --desc "second	job" --unit hs-job-beta-2)
$W run "$b"; $W step "$b" 2 5 "Copy data"; $W progress "$b" 10 100 files
$W run "$a"; $W finish "$a" 0
sleep 1
o=$($W new --slug orch --desc "orchestrator" --unit hs-job-orch-1 --kind orchestration); $W run "$o"
c1=$($W new --slug orch-one --desc "step one" --unit hs-job-orch-one-1 --parent "$o" --kind step); $W run "$c1"
sleep 1
c2=$($W new --slug orch-two --desc "step two" --unit hs-job-orch-two-1 --parent "$o" --kind step); $W run "$c2"; $W finish "$c2" 1
printf 'not json' > "$HS_JOBS_DIR/20260101-000000-junk-abcd.json"
printf '[1,2]' > "$HS_JOBS_DIR/20260101-000001-list-abcd.json"

echo "-- the same lines as job-records.py"
for args in "" "1" "2" "--state ok" "--state failed" "--state running" "--parent $o" "--parent $a" "--parent nope" "--bogus" "--state" "9999" "--state ok 1"; do
  read -ra words <<<"$args"
  want=$($PY ${words[@]+"${words[@]}"} 2>&1; echo "rc=$?"); got=$($RS ${words[@]+"${words[@]}"} 2>&1; echo "rc=$?")
  # the message of a refusal differs in words, its exit code does not
  case "$args" in "--parent nope"|"--bogus"|"--state") check_eq "args '$args': both fail with 1" "1" "$(printf '%s\n%s\n' "${want##*rc=}" "${got##*rc=}" | sort -u | tr -d '\n' | grep -x 1 >/dev/null && echo 1 || echo "py=${want##*rc=} rust=${got##*rc=}")" ;;
    *) check_eq "args '$args'" "$want" "$got" ;; esac
done
check_eq "--probe says the command is there" "job-records" "$($RS --probe)"

echo "-- with history.db: a job that has only a row"
python3 "$SCRIPTS/state-db.py" emit storage.one s t >/dev/null
printf 'history\n' > "$WORK/state/settings/historyStore"
H() { "$bin" history "$@"; }
check "move copies the finished jobs" bash -c "'$bin' history move | grep -q '^jobs'"
line_of_file=$($RS --state ok | grep "^$a	")
rm -f "$HS_JOBS_DIR/$a.json"
check_eq "the job without a file is still listed" "yes" "$($RS | cut -f1 | grep -qx "$a" && echo yes || echo no)"
check_eq "its line is the line the file gave" "$line_of_file" "$($RS --state ok | grep "^$a	")"
check_eq "job-record get returns its record" "ok" "$("$bin" job-record get "$a" | python3 -c 'import json,sys; print(json.load(sys.stdin)["state"])')"
check_eq "a job with a file is not listed twice" "1" "$($RS | cut -f1 | grep -cx "$b")"
export HOBNIX_BIN=$bin
J="bash $SCRIPTS/jobs.sh"
check_eq "hs sys jobs records lists the job that has only a row" "yes" "$($J --records | cut -f1 | grep -qx "$a" && echo yes || echo no)"
check_eq "hs sys jobs record returns it" "ok" "$($J --record "$a" | python3 -c 'import json,sys; print(json.load(sys.stdin)["state"])')"
# the file of the ended child was renamed by the move (ADR 0043, S3): job-records.py sees the live file only, the core also its row
check_eq "the children of an orchestration are the same as with job-records.py, and the ended child comes from its row" "$($PY --parent "$o")" "$($J --children "$o" | grep -v "^$c2	")"
check_eq "the ended child is listed too" "yes" "$($J --children "$o" | cut -f1 | grep -qx "$c2" && echo yes || echo no)"
printf 'state\n' > "$WORK/state/settings/historyStore"
check_eq "with the setting state jobs.sh reads the files as before" "no" "$($J --records | cut -f1 | grep -qx "$a" && echo yes || echo no)"
check_eq "with the setting state the row is not used" "no" "$($RS | cut -f1 | grep -qx "$a" && echo yes || echo no)"
check_eq "and get fails as before" "1" "$("$bin" job-record get "$a" >/dev/null 2>&1; echo $?)"
finish

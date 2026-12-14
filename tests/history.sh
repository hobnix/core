#!/usr/bin/env bash
# scripts/history.sh: hs history status | move | back over a fake `hobnix` (the core's own tests cover what it does; tests/history-move.sh runs the
# real binary). No root, no terminal.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en HS_CALLER=test HS_HISTORY_NOROOT=1
fake=$WORK/hobnix
cat > "$fake" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >> "$FAKE_LOG"
case "$2" in
  status) printf 'store\tstate\nstate\t3\t3\nhistory\t-\t-\nmoved\t-\njobs\t-\n' ;;
  move)   [ -z "${FAKE_FAIL:-}" ] || exit 1; printf 'moved\t3\njobs\t2\t0\t1\t1\n' ;;
  back)   [ -z "${FAKE_FAIL:-}" ] || exit 2; printf 'returned\t2\njobs\t1\t3\n' ;;
  restore) [ -z "${FAKE_FAIL:-}" ] || exit 1; printf 'restored\t%s\t4096\t/var/lib/hs/%s.before-restore-1\n' "$3" "$3" ;;
  housekeeping) [ -z "${FAKE_FAIL:-}" ] || exit 1
          if [ -n "${FAKE_SKIP:-}" ]; then printf 'skipped\tthe setting historyStore is state\n'; else printf 'housekeeping\t1\t2\t3\t4\t5\t12345\n'; fi ;;
esac
FAKE
chmod +x "$fake"
export HOBNIX_BIN=$fake FAKE_LOG=$WORK/log
H() { bash "$SCRIPTS/history.sh" "$@" 2>&1 </dev/null; }

echo "-- status"
out=$(H status)
check_match "shows the setting" "historyStore +state" "$out"
check_match "shows both files" "state.db events +3 \(newest 3\)" "$out"
check_match "no history.db yet" "history.db events +- \(newest -\)" "$out"
check_eq "the default word is status" "$out" "$(H)"

echo "-- move"
: > "$FAKE_LOG"
out=$(H move || true)
check_match "without a terminal the plan is shown and --yes is asked for" "Plan: move the event log.*(run it at a terminal or add --yes)" "$(tr '\n' ' ' <<<"$out")"
check_eq "nothing was run" "0" "$(grep -c move "$FAKE_LOG" || true)"
out=$(H move --yes)
check_match "events copied" "3 events copied" "$out"
check_match "jobs counted" "Job records: 2 new, 0 already there, 1 still running" "$out"
check_match "files that are no record are named as a number" "1 files in the job folder are no job record" "$out"
check_match "the next step is told" "hs config set historyStore history" "$out"
check_eq "a failed move is a failure" "1" "$(FAKE_FAIL=1 bash "$SCRIPTS/history.sh" move --yes >/dev/null 2>&1 </dev/null; echo $?)"

echo "-- back"
out=$(H back --yes)
check_match "events given back" "2 events given back" "$out"
check_match "and the job files" "1 job files renamed back, 3 written from history.db" "$out"
check_eq "a failed back is a failure" "1" "$(FAKE_FAIL=1 bash "$SCRIPTS/history.sh" back --yes >/dev/null 2>&1 </dev/null; echo $?)"
check_match "and says what to check" "historyStore set to state" "$(FAKE_FAIL=1 H back --yes || true)"

echo "-- housekeeping"
out=$(H housekeeping --yes)
check_match "what was removed" "Removed: 1 short-lived, 2 raw, 3 old normal events, details of 4 jobs; 5 more because of the storage limit" "$out"
check_match "and the size" "history.db uses 12345 bytes" "$out"
check_match "skipped while the setting is state" "Nothing to do: the setting historyStore is state" "$(FAKE_SKIP=1 H housekeeping --yes)"
check_match "without a terminal the plan asks for --yes" "run it at a terminal or add --yes" "$(H housekeeping || true)"
check_match "the timer needs no answer" "Removed: 1 short-lived" "$(HS_CALLER=timer H housekeeping)"
check_eq "a failed run fails" "1" "$(FAKE_FAIL=1 bash "$SCRIPTS/history.sh" housekeeping --yes >/dev/null 2>&1 </dev/null; echo $?)"

echo "-- restore: a typed name, services stopped, a copy there"
mkdir -p "$WORK/saved"
printf 'x' > "$WORK/saved/history.db"
cat > "$WORK/systemctl" <<'SC'
#!/usr/bin/env bash
[ "$1" = is-active ] && [ "$3" = "${FAKE_ACTIVE:-none}.service" ]
SC
chmod +x "$WORK/systemctl"
export HS_SYSTEMCTL=$WORK/systemctl
R() { bash "$SCRIPTS/history.sh" restore "$@" 2>&1; }
check_match "needs to know which database" "Which database" "$(R </dev/null || true)"
check_match "no copy in the folder" "No copy at $WORK/none/history.db" "$(R history.db --from "$WORK/none" </dev/null || true)"
check_match "a running service stops it" "Stop these first.*hobnixd" "$(FAKE_ACTIVE=hobnixd R history.db --from "$WORK/saved" </dev/null || true)"
check_match "without a terminal it stops" "run it at a terminal" "$(R history.db --from "$WORK/saved" </dev/null || true)"
: > "$FAKE_LOG"
check_match "a wrong name changes nothing" "Cancelled: nothing was changed" "$(HS_HISTORY_STDIN=1 R history.db --from "$WORK/saved" <<<"nope" || true)"
check_eq "and the core was not asked" "0" "$(grep -c restore "$FAKE_LOG" || true)"
out=$(HS_HISTORY_STDIN=1 R history.db --from "$WORK/saved" <<<"history.db")
check_match "the typed name puts it back" "history.db is back \(4096 bytes\)" "$out"
check_match "and says where the old file is" "The file it replaced is kept: /var/lib/hs/history.db.before-restore-1" "$out"
check_match "--yes does not replace the typed name" "Cancelled" "$(HS_HISTORY_STDIN=1 R history.db --yes --from "$WORK/saved" <<<"" || true)"
check_eq "a failed restore fails" "1" "$(HS_HISTORY_STDIN=1 FAKE_FAIL=1 bash "$SCRIPTS/history.sh" restore history.db --from "$WORK/saved" >/dev/null 2>&1 <<<"history.db"; echo $?)"

echo "-- words"
check_eq "a wrong word fails" "1" "$(bash "$SCRIPTS/history.sh" frobnicate >/dev/null 2>&1; echo $?)"
check_eq "a wrong option fails" "1" "$(bash "$SCRIPTS/history.sh" status --force >/dev/null 2>&1; echo $?)"

echo "-- root"
if [ "$(id -u)" != 0 ]; then
  check_match "move needs root" "sudo hs history move" "$(HS_HISTORY_NOROOT='' H move --yes || true)"
else
  echo "  (running as root: the root check is not tried)"
fi
finish

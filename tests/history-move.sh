#!/usr/bin/env bash
# The move of the event log into history.db and the way back (hobnix/core#1340, ADR 0042): `hobnix history status|move|back` against a
# state.db that state-db.py made, with the Python and the Rust writer on both sides. The binary: HOBNIX_BIN, else rust/target/debug|release/
# hobnix; without one, or off Linux, the test is skipped. No root, python3 only. Where nix is there it runs in scripts/dev/rust-shell.nix
# (a binary that was built with an older SQLite of the system refuses to write).
if [ -z "${CI:-}${HOBNIX_RUST_SHELL:-}" ] && [ "$(uname -s)" = Linux ] && command -v nix-shell >/dev/null; then
  exec nix-shell "$(dirname "$0")/../scripts/dev/rust-shell.nix" --run "$(printf 'exec bash %q' "$0")"
fi
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
command -v python3 >/dev/null || { echo "python3 missing: skipped"; exit 0; }
wp() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else echo "$1"; fi; }
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ] && [ "$(uname -s)" = Linux ]; then
  for b in "$ROOT/rust/target/debug/hobnix" "$ROOT/rust/target/release/hobnix"; do [ -x "$b" ] && { bin=$b; break; }; done
fi
[ -x "$bin" ] || { echo "no hobnix binary: skipped"; exit 0; }
export HS_PLAIN=1 HS_LANG=en HS_CALLER=test PYTHONUTF8=1
mkdir -p "$WORK/state/settings" "$WORK/pe"
HS_STATE_DIR=$(wp "$WORK/state") HS_PKG_EVENTS_DIR=$(wp "$WORK/pe") HS_SCRIPTS=$(wp "$SCRIPTS")
export HS_STATE_DIR HS_PKG_EVENTS_DIR HS_SCRIPTS
unset HS_STATE_DB HS_HISTORY_DB HS_SETTINGS_DIR
HS_JOBS_DIR=$(wp "$WORK/jobs"); export HS_JOBS_DIR
SD=$SCRIPTS/state-db.py
setting() { printf '%s\n' "$1" > "$WORK/state/settings/historyStore"; }
rows() { python3 -c "import sqlite3,sys; print(','.join(str(r[0]) for r in sqlite3.connect(sys.argv[1]).execute('SELECT id FROM events ORDER BY id')))" "$(wp "$WORK/state/$1")"; }
H() { "$bin" history "$@"; }

mkdir -p "$HS_JOBS_DIR"
job() { printf '{"id":"%s","slug":"backup","source":"cli","initiator":"alice","queued":"2026-11-30T10:00:00Z","started":"2026-11-30T10:00:05Z","ended":"%s","state":"%s","exit":0}\n' "$1" "$2" "$3" > "$HS_JOBS_DIR/$1.json"; }
job 20261130-100000-backup-abcd 2026-11-30T10:01:05Z ok
job 20261130-110000-backup-efgh 2026-11-30T10:00:35Z failed
job 20261201-090000-backup-ijkl null running
printf 'not json' > "$HS_JOBS_DIR/20261130-120000-x-aaaa.json"
jobrows() { python3 -c "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute('SELECT COUNT(*) FROM jobs').fetchone()[0])" "$(wp "$WORK/state/history.db")"; }

echo "-- before the move"
for k in one two three; do python3 "$SD" emit "storage.$k" s t >/dev/null; done
check_eq "state.db has the rows" "1,2,3" "$(rows state.db)"
check_eq "status: setting, state, no history" "$(printf 'store\tstate\nstate\t3\t3\nhistory\t-\t-\nmoved\t-\njobs\t-')" "$(H status)"
check_eq "status makes no file" "no" "$(test -e "$WORK/state/history.db" && echo yes || echo no)"
check_eq "back without a history.db is missing (exit 2)" "2" "$(H back >/dev/null 2>&1; echo $?)"

echo "-- move"
check_eq "move copies the rows and the finished jobs" "$(printf 'moved\t3\njobs\t2\t0\t1\t1')" "$(H move 2>/dev/null)"
check_out "and names what is no record" "not a job record: 20261130-120000-x-aaaa.json" bash -c "'$bin' history move 2>&1 >/dev/null"
check_eq "history.db has the two jobs" "2" "$(jobrows)"
check_eq "the job files stay" "4" "$(ls "$HS_JOBS_DIR" | wc -l | tr -d ' ')"
check_eq "history.db has the same ids" "1,2,3" "$(rows history.db)"
check_eq "state.db is untouched" "1,2,3" "$(rows state.db)"
check_eq "status after the move" "$(printf 'store\tstate\nstate\t3\t3\nhistory\t3\t3\nmoved\t3\njobs\t2')" "$(H status)"
check_eq "a second move copies nothing" "$(printf 'moved\t0\njobs\t0\t2\t1\t1')" "$(H move 2>/dev/null)"
check_eq "and the totals stay as they were" "$(printf '2\t1\t90000')" "$(python3 -c "import sqlite3,sys; print('\t'.join(map(str, sqlite3.connect(sys.argv[1]).execute(\"SELECT count, failures, duration_ms FROM daily WHERE operation='backup'\").fetchone())))" "$(wp "$WORK/state/history.db")")"
check_eq "history.db is private" "600" "$(stat -c %a "$WORK/state/history.db" 2>/dev/null || stat -f %Lp "$WORK/state/history.db")"
check_eq "a wrong word is a usage error" "2" "$(H frobnicate >/dev/null 2>&1; echo $?)"

echo "-- writes after the setting: both writers, one file, ids go on"
setting history
python3 "$SD" emit storage.four s t >/dev/null
"$bin" event-emit storage.five s t
check_eq "history.db has the new rows" "1,2,3,4,5" "$(rows history.db)"
check_eq "state.db got none" "1,2,3" "$(rows state.db)"

echo "-- the way back"
check_eq "back is refused while the setting says history" "1" "$(H back >/dev/null 2>&1; echo $?)"
setting state
check_eq "back gives the new rows" "$(printf 'returned\t2')" "$(H back | head -n 1)"
check_eq "state.db has every id" "1,2,3,4,5" "$(rows state.db)"
check_eq "a second back gives nothing" "$(printf 'returned\t0')" "$(H back | head -n 1)"
python3 "$SD" emit storage.six s t >/dev/null
check_eq "the next id goes on" "1,2,3,4,5,6" "$(rows state.db)"

echo "-- backup: a whole copy of both databases, the live files untouched"
bk=$WORK/bk; mkdir -p "$bk"
out=$(H backup "$bk")
check_match "both files are saved" "^backup	state.db	[0-9]+
backup	history.db	[0-9]+$" "$out"
check_eq "the copy of history.db has the ids" "1,2,3,4,5" "$(python3 -c "import sqlite3,sys; print(','.join(str(r[0]) for r in sqlite3.connect(sys.argv[1]).execute('SELECT id FROM events ORDER BY id')))" "$(wp "$bk/history.db")")"
check_eq "and is whole" "ok" "$(python3 -c "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute('PRAGMA integrity_check').fetchone()[0])" "$(wp "$bk/history.db")")"
check_eq "and is private" "600" "$(stat -c %a "$bk/history.db" 2>/dev/null || stat -f %Lp "$bk/history.db")"
check_eq "only the two copies are there: no partial, -wal or -shm file" "2" "$(find "$bk" -type f | wc -l | tr -d ' ')"
check_eq "a folder that is not there is missing (exit 2)" "2" "$(H backup "$WORK/none" >/dev/null 2>&1; echo $?)"
check_eq "the copy can be the new history.db: status reads it" "$(printf 'store\tstate\nstate\t-\t-\nhistory\t5\t5\nmoved\t3\njobs\t2')" "$(HS_STATE_DIR=$(wp "$bk") HS_STATE_DB=$(wp "$bk/none.db") "$bin" history status)"

echo "-- housekeeping: only while the log is in history.db; old rows go by class"
check_eq "skipped while the setting is state" "$(printf 'skipped\tthe setting historyStore is state')" "$(H housekeeping)"
setting history
python3 - "$(wp "$WORK/state/history.db")" <<'PY'
import sqlite3, sys, time
now = int(time.time())
c = sqlite3.connect(sys.argv[1])
for id, age, cls in ((100, 10, "ephemeral"), (101, 400, "normal"), (102, 400, "important"), (103, 1, "normal")):
    c.execute("INSERT INTO events (id, time, kind, class) VALUES (?, ?, 'old.row', ?)", (id, now - age * 86400, cls))
c.commit()
PY
check_eq "removes the old short-lived and old normal row" "$(printf 'housekeeping\t1\t0\t1\t0\t0')" "$(H housekeeping 2>/dev/null | cut -f1-6)"
check_eq "the old important and the new rows stay" "1,2,3,4,5,102,103" "$(python3 -c "import sqlite3,sys; print(','.join(str(r[0]) for r in sqlite3.connect(sys.argv[1]).execute('SELECT id FROM events ORDER BY id')))" "$(wp "$WORK/state/history.db")")"
check_eq "a second run removes nothing" "$(printf 'housekeeping\t0\t0\t0\t0\t0')" "$(H housekeeping 2>/dev/null | cut -f1-6)"
printf 'many\n' > "$WORK/state/settings/historyMaxGB"
check_eq "a limit that is no number is refused" "1" "$(H housekeeping >/dev/null 2>&1; echo $?)"
rm -f "$WORK/state/settings/historyMaxGB"
setting state

echo "-- restore: the saved copy becomes the live database, the old file is kept"
python3 -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute(\"INSERT INTO events (id, time, kind) VALUES (999, 1, 'after.backup')\"); c.commit()" "$(wp "$WORK/state/history.db")"
out=$(H restore history.db "$bk")
check_match "says what it did" "^restored	history.db	[0-9]+	.*history.db.before-restore-[0-9]+$" "$out"
check_eq "the live file has the copy's ids" "1,2,3,4,5" "$(rows history.db)"
aside=$(cut -f4 <<<"$out")
check_eq "the file it replaced is kept with its newer row" "yes" "$(python3 -c "import sqlite3,sys; print('yes' if sqlite3.connect(sys.argv[1]).execute('SELECT COUNT(*) FROM events WHERE id = 999').fetchone()[0] == 1 else 'no')" "$aside")"
check_eq "a database that is not a name of ours is refused" "1" "$(H restore other.db "$bk" >/dev/null 2>&1; echo $?)"
check_eq "a folder without the copy is missing (exit 2)" "2" "$(H restore history.db "$WORK/none" >/dev/null 2>&1; echo $?)"
check_eq "the restored file is a database the core opens" "$(printf 'store\tstate\nstate\t6\t6\nhistory\t5\t5\nmoved\t3\njobs\t2')" "$(H status)"

echo "-- a job that ends is also a row while the log is in history.db"
hjob() { python3 -c "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute(sys.argv[2]).fetchone()[0])" "$(wp "$WORK/state/history.db")" "$1"; }
setting history
id=$("$bin" job-record new --slug mirror --desc "mirror test" --source cli)
"$bin" job-record run "$id"
check_eq "a job that runs is not a row" "0" "$(hjob "SELECT COUNT(*) FROM jobs WHERE id = '$id'")"
"$bin" job-record finish "$id" 0
check_eq "the ended job is a row" "ok" "$(hjob "SELECT state FROM jobs WHERE id = '$id'")"
check_eq "and has a day total" "1" "$(hjob "SELECT count FROM daily WHERE operation = 'mirror'")"
check_eq "the record file was renamed (ADR 0043, S3)" "no yes" "$([ -f "$HS_JOBS_DIR/$id.json" ] && echo yes || echo no) $([ -f "$HS_JOBS_DIR/$id.json.moved" ] && echo yes || echo no)"
setting state
id2=$("$bin" job-record new --slug mirror --desc "mirror again" --source cli)
"$bin" job-record run "$id2"; "$bin" job-record finish "$id2" 0
check_eq "with the setting state no row is written" "0" "$(hjob "SELECT COUNT(*) FROM jobs WHERE id = '$id2'")"
check_eq "and the file stays" "yes" "$([ -f "$HS_JOBS_DIR/$id2.json" ] && echo yes || echo no)"

echo "-- the way back for the job files (ADR 0043, S4)"
check_eq "before back the ended job has only its moved file" "no yes" "$([ -f "$HS_JOBS_DIR/$id.json" ] && echo yes || echo no) $([ -f "$HS_JOBS_DIR/$id.json.moved" ] && echo yes || echo no)"
lost=$("$bin" job-record new --slug lost --desc "row only" --source cli)
setting history
"$bin" job-record run "$lost"; "$bin" job-record finish "$lost" 0
setting state
rm -f "$HS_JOBS_DIR/$lost.json.moved"
check_eq "back renames the moved file and writes the one that only has a row" "$(printf 'jobs\t1\t1')" "$(H back | sed -n 2p)"
check_eq "the moved job has its file again, the .moved file is gone" "yes no" "$([ -f "$HS_JOBS_DIR/$id.json" ] && echo yes || echo no) $([ -f "$HS_JOBS_DIR/$id.json.moved" ] && echo yes || echo no)"
check_eq "the job that had only a row has its file again" "ok" "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["state"])' "$HS_JOBS_DIR/$lost.json")"
check_eq "a second back changes no file" "$(printf 'jobs\t0\t0')" "$(H back | sed -n 2p)"
check_eq "job-record.py reads the job again with the setting state" "ok" "$(python3 "$SCRIPTS/job-record.py" get "$lost" | python3 -c 'import json,sys; print(json.load(sys.stdin)["state"])')"
finish

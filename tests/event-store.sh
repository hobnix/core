#!/usr/bin/env bash
# The event log follows the setting historyStore (ADR 0042): scripts/lib/event_store.py with scripts/state-db.py (writer and readers).
# history.db is made by the core in production; here a small copy of its schema stands in (rust/hobnix-core/src/db/history.rs is
# authoritative, its own tests check it). python3 stdlib only, no root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
command -v python3 >/dev/null || { echo "python3 missing: skipped"; exit 0; }
wp() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else echo "$1"; fi; }
export HS_PLAIN=1 HS_LANG=en HS_CALLER=test
export HS_STATE_DIR HS_SETTINGS_DIR HS_SCRIPTS
HS_STATE_DIR=$(wp "$WORK/state") HS_SETTINGS_DIR=$(wp "$WORK/state/settings") HS_SCRIPTS=$(wp "$SCRIPTS")
mkdir -p "$WORK/state/settings"
SDB() { python3 "$(wp "$SCRIPTS")/state-db.py" "$@"; }
setting() { printf '%s\n' "$1" > "$WORK/state/settings/historyStore"; }
count() { python3 -c "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute(sys.argv[2]).fetchone()[0])" "$(wp "$1")" "$2"; }
make_history() {   # the file the core makes: $1 = yes when the move of the old events ran
  python3 - "$(wp "$WORK/state/history.db")" "$1" <<'PY'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
c.execute("PRAGMA journal_mode=WAL")
c.executescript("""
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, time INTEGER NOT NULL, kind TEXT NOT NULL, subject TEXT, text TEXT,
  source TEXT NOT NULL DEFAULT 'storage', level TEXT NOT NULL DEFAULT 'info', payload TEXT, v INTEGER NOT NULL DEFAULT 1,
  class TEXT NOT NULL DEFAULT 'normal' CHECK (class IN ('important','normal','ephemeral','metric')), package TEXT, person TEXT,
  repeats INTEGER NOT NULL DEFAULT 1, first_time INTEGER);
PRAGMA user_version=1;""")
if sys.argv[2] == "yes":
    c.execute("INSERT INTO meta VALUES ('events_moved_up_to', '3')")
    c.execute("INSERT INTO events (id, time, kind, subject, text) VALUES (3, 1, 'old', 'o', 'an old row')")
c.commit()
PY
}
ST=$WORK/state/state.db HI=$WORK/state/history.db

echo "-- state (the default): as before"
check_eq "emit works" "0" "$(SDB emit storage.one a 'first' >/dev/null 2>&1; echo $?)"
check_eq "row in state.db" "1" "$(count "$ST" "SELECT COUNT(*) FROM events WHERE kind='one'")"
check_out "event-list reads it" "storage	one	a" bash -c "python3 '$(wp "$SCRIPTS")/state-db.py' event-list 5"

echo "-- history without the file: nothing is made, nothing is lost silently"
setting history
check_eq "emit fails" "1" "$(SDB emit storage.two a 'second' >/dev/null 2>&1; echo $?)"
check_out "and says why" "no history database" bash -c "python3 '$(wp "$SCRIPTS")/state-db.py' emit storage.two a x 2>&1 || true"
check_eq "history.db was not made" "no" "$(test -e "$HI" && echo yes || echo no)"
check_eq "state.db got no row" "0" "$(count "$ST" "SELECT COUNT(*) FROM events WHERE kind='two'")"

echo "-- history before the move: refused"
make_history no
check_eq "emit fails" "1" "$(SDB emit storage.three a 'third' >/dev/null 2>&1; echo $?)"
check_out "and says why" "no moved events" bash -c "python3 '$(wp "$SCRIPTS")/state-db.py' emit storage.three a x 2>&1 || true"
check_eq "no row in history.db" "0" "$(count "$HI" "SELECT COUNT(*) FROM events")"

echo "-- history after the move: the row goes there, with its class, and state.db is left alone"
rm -f "$HI" "$HI-wal" "$HI-shm"; make_history yes
check_eq "emit works" "0" "$(SDB emit storage.four a 'fourth' >/dev/null 2>&1; echo $?)"
check_eq "row in history.db" "1" "$(count "$HI" "SELECT COUNT(*) FROM events WHERE kind='four'")"
check_eq "its id follows the old one" "4" "$(count "$HI" "SELECT id FROM events WHERE kind='four'")"
check_eq "stored class" "normal" "$(python3 -c "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute(\"SELECT class FROM events WHERE kind='four'\").fetchone()[0])" "$(wp "$HI")")"
check_eq "state.db got no row" "0" "$(count "$ST" "SELECT COUNT(*) FROM events WHERE kind='four'")"
check_out "event-list reads history.db" "storage	four	a" bash -c "python3 '$(wp "$SCRIPTS")/state-db.py' event-list 5"
check_eq "and not state.db" "0" "$(SDB event-list 5 2>/dev/null | grep -c 'one' || true)"

echo "-- a setting that is neither value: no write, readers stay on state.db"
setting both
check_eq "emit fails" "1" "$(SDB emit storage.five a 'fifth' >/dev/null 2>&1; echo $?)"
check_eq "nothing in history.db" "0" "$(count "$HI" "SELECT COUNT(*) FROM events WHERE kind='five'")"
check_out "the reader falls back to state.db" "storage	one	a" bash -c "python3 '$(wp "$SCRIPTS")/state-db.py' event-list 5"

echo "-- web and extension readers use the same rule"
setting history
check_out "read_path is history.db" "history.db" python3 -c "
import importlib.util,sys
s=importlib.util.spec_from_file_location('e','$(wp "$SCRIPTS")/lib/event_store.py'); m=importlib.util.module_from_spec(s); s.loader.exec_module(m); print(m.read_path())"
check_out "ext_service reads history.db" "history.db$" python3 -c "
import importlib.util
s=importlib.util.spec_from_file_location('x','$(wp "$SCRIPTS")/lib/ext_service.py'); m=importlib.util.module_from_spec(s); s.loader.exec_module(m)
print(m.event_log_path())"
check_eq "and its newest event is the history row" "4" "$(python3 -c "
import importlib.util
s=importlib.util.spec_from_file_location('x','$(wp "$SCRIPTS")/lib/ext_service.py'); m=importlib.util.module_from_spec(s); s.loader.exec_module(m)
print(m.db_latest())")"

echo "-- the class of a core kind comes from lib/event-classes.tsv"
cls() { python3 -c "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute(\"SELECT class FROM events WHERE source=? AND kind=?\", (sys.argv[2], sys.argv[3])).fetchone()[0])" "$(wp "$HI")" "$1" "$2"; }
SDB emit storage.missing disk 'missing' >/dev/null 2>&1; SDB emit live.collector-failed topic 'status' >/dev/null 2>&1
check_eq "a kind of the list is important" "important" "$(cls storage missing)"
check_eq "a status kind of the list is ephemeral" "ephemeral" "$(cls live collector-failed)"
finish

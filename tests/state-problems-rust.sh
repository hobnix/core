#!/usr/bin/env bash
# `hobnix state problems` (hobnix_core::ops::state::problems) and `scripts/state.sh problems` (scripts/state-db.py) side by side, over the same
# state database, which is made by the schema of state-db.py itself and filled by the test. The contract is stdout byte for byte and the exit code.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - a disk without a time of its last sight that is missing (python stops with a TypeError, the program prints the day of second 0);
#   - a meta table that does not exist, or a value of it that is a number and no text (python stops with an AttributeError);
#   - a time zone that is not set in the environment of the test (both use /etc/localtime then, which the test does not set up).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, python3 or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_PYTHON HS_STATE_STALE HS_SMART_STALE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_CALLER=test HS_SCRIPTS=$SCRIPTS HS_STATE_DIR=$WORK/state HS_STATE_DB=$WORK/state/state.db
export TZ=UTC HS_NOW=1800000000 HS_EVENT_NOROOT=1
mkdir -p "$HS_STATE_DIR"

compare() {   # compare <what> <lines>
  bash "$SCRIPTS/state.sh" problems </dev/null >"$WORK/sh.out" 2>"$WORK/sh.err"; echo $? > "$WORK/sh.rc"
  "$bin" state problems </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err"; echo $? > "$WORK/rs.rc"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 1200) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 1200) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: lines" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}
# the schema of state-db.py, then the rows the test says (python's sqlite3 in both steps)
fresh() {
  rm -f "$HS_STATE_DB" "$HS_STATE_DB"-wal "$HS_STATE_DB"-shm
  python3 - "$SCRIPTS/state-db.py" <<'PY'
import importlib.util, sys
spec = importlib.util.spec_from_file_location("state_db", sys.argv[1])
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
m.open_rw().close()
PY
}
sql() { python3 -c 'import sqlite3, sys
c = sqlite3.connect(sys.argv[1]); c.executescript(sys.argv[2]); c.commit()' "$HS_STATE_DB" "$1"; }
NOW=$HS_NOW

echo "-- no database"
rm -f "$HS_STATE_DB"
compare "no file" 0

echo "-- the disks"
fresh
compare "an empty database" 0
sql "INSERT INTO disks (serial, model, dev, first_seen, last_seen, state, note, worse) VALUES
  ('S1', 'WD Red', 'sdb', 1, 1700000000, 'missing', NULL, 0),
  ('S2', 'WD Red', 'sdc', 1, $NOW, 'ok', '5 reallocated sectors', 1),
  ('S3', 'T7', 'sdd', 1, $NOW, 'ok', 'covered by the daily check', 1),
  ('dev:sde', NULL, 'sde', 1, $NOW, 'ok', NULL, 1),
  ('S5', 'Fine', 'sdf', 1, $NOW, 'ok', NULL, 0),
  ('S6', 'Gone and worse', 'sdg', 1, 1000000000, 'missing', 'x', 1);"
compare "a missing disk, a worse one, one without a model, one worse and missing" 5
sql "INSERT INTO baseline (serial, level, dev, note) VALUES ('S3', 'healthy', 'sdd', NULL);"
compare "a worse disk that has a daily reading is left to the daily check" 4

echo "-- the daily check"
sql "DELETE FROM baseline; INSERT INTO baseline (serial, level, dev, note) VALUES
  ('S2', 'failing', 'sdc', 'realloc +40'),
  ('S3', 'watch', 'sdd', 'wear +3'),
  ('S1', 'failing', 'sdb', 'but missing'),
  ('S5', 'healthy', 'sdf', 'fine'),
  ('NOPE', 'watch', 'sdz', NULL);"
compare "failing, watch, a missing one, a healthy one, one the inventory does not know" 6

echo "-- the clocks"
sql "DELETE FROM baseline; INSERT OR REPLACE INTO meta (key, value) VALUES ('collect_time', '$((NOW - 1800))'), ('baseline_time', '$((NOW - 2 * 86400 - 3600))');"
compare "exactly at the limits" 5
sql "INSERT OR REPLACE INTO meta (key, value) VALUES ('collect_time', '$((NOW - 1801))'), ('baseline_time', '$((NOW - 2 * 86400 - 3601))');"
compare "one second over the limits" 7
sql "INSERT OR REPLACE INTO meta (key, value) VALUES ('collect_time', '$((NOW - 7200))'), ('baseline_time', '$((NOW - 9 * 86400))');"
compare "two hours and nine days" 7
sql "INSERT OR REPLACE INTO meta (key, value) VALUES ('collect_time', 'x1'), ('baseline_time', ' $((NOW - 9 * 86400)) ');"
compare "a time that is no number, one with blanks" 6
export HS_STATE_STALE=10 HS_SMART_STALE=100
sql "INSERT OR REPLACE INTO meta (key, value) VALUES ('collect_time', '$((NOW - 11))'), ('baseline_time', '$((NOW - 101))');"
compare "the limits of the environment" 7
unset HS_STATE_STALE HS_SMART_STALE

echo "-- a database without the daily check"
sql "DROP TABLE baseline;"
compare "no table baseline" 5
finish

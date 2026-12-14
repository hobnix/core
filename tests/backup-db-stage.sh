#!/usr/bin/env bash
# The part of `hs backup` that keeps state.db and history.db whole in the host snapshot (hobnix/core#1340, ADR 0042 item 5): stage_databases,
# db_excludes and db_unsaved of scripts/backup.sh, cut out of it and run against the real `hobnix history backup`. The binary: HOBNIX_BIN, else
# rust/target/debug|release/hobnix; without one the test is skipped. No root, no restic (tests/backup.sh runs the whole backup).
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
export HOBNIX_BIN=$bin STATE=$WORK/state HS_STATE_DIR=$WORK/state HS_PLAIN=1
mkdir -p "$STATE"
# the functions as they are in the script
eval "$(awk '/^DB_STAGE=/ {on = 1} on {print} on && /^db_unsaved\(\) \{/ {inside = 1} inside && /^}/ {exit}' "$SCRIPTS/backup.sh")"
declare -F stage_databases db_excludes db_unsaved >/dev/null || { fail "the functions are not in backup.sh"; finish; exit $?; }
DB_STAGE=$STATE/backup-db

echo "-- no database yet: nothing to copy, nothing to exclude"
check "staging works" stage_databases
check_eq "no exclude" "" "$(db_excludes)"
check_eq "nothing unsaved" "" "$(db_unsaved)"

echo "-- both databases"
python3 "$SCRIPTS/state-db.py" emit storage.one s t >/dev/null
python3 -c "
import sqlite3,sys
c=sqlite3.connect(sys.argv[1]); c.execute('PRAGMA journal_mode=WAL'); c.execute('CREATE TABLE x(a)'); c.commit()" "$STATE/history.db"
check "staging works" stage_databases
check_eq "the copy of state.db is there" "yes" "$([ -s "$DB_STAGE/state.db" ] && echo yes || echo no)"
check_eq "the live files are excluded: both databases, three names each" "12" "$(db_excludes | wc -l | tr -d ' ')"
check_eq "each exclude is a flag and the live path" "--exclude|$STATE/state.db" "$(db_excludes | sed -n '1,2p' | paste -sd'|' -)"
check_match "and its wal" "$STATE/state.db-wal" "$(db_excludes)"
check_eq "nothing unsaved" "" "$(db_unsaved)"
check_eq "the staging folder is private" "700" "$(stat -c %a "$DB_STAGE" 2>/dev/null || stat -f %Lp "$DB_STAGE")"

echo "-- a copy that failed: the live file stays in, and is named"
HOBNIX_BIN=/nonexistent
check_eq "staging fails" "1" "$(stage_databases; echo $?)"
check_eq "no exclude: the file goes in as before" "" "$(db_excludes)"
check_match "the databases are named" "state.db" "$(db_unsaved)"
finish

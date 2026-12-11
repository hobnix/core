#!/usr/bin/env bash
# scripts/hs_ext.py history_store(): which file holds the event log (setting historyStore, ADR 0042). Python stdlib only, no root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
command -v python3 >/dev/null || { echo "python3 missing: skipped"; exit 0; }
wp() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else echo "$1"; fi; }
export HS_SETTINGS_DIR HS_STATE_DIR
HS_SETTINGS_DIR=$(wp "$WORK/settings") HS_STATE_DIR=$(wp "$WORK/state")
mkdir -p "$WORK/settings"
ask() { python3 -c "import sys; sys.path.insert(0, sys.argv[1]); import hs_ext; print(hs_ext.history_store())" "$(wp "$SCRIPTS")" 2>&1; }

echo "-- no setting: state.db, as before"
check_eq "no file" "state" "$(ask)"
printf '\n' > "$WORK/settings/historyStore"
check_eq "empty file" "state" "$(ask)"

echo "-- the two values"
printf 'state\n' > "$WORK/settings/historyStore"
check_eq "state" "state" "$(ask)"
printf 'history\n' > "$WORK/settings/historyStore"
check_eq "history" "history" "$(ask)"

echo "-- anything else is an error, not a guess"
printf 'History\n' > "$WORK/settings/historyStore"
check_out "wrong case" 'must be "state" or "history"' ask
finish

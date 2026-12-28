#!/usr/bin/env bash
# help: the live state the web interface shows: ask the collector to read again, see its topics, check them
# help.de: der Live-Zustand der Weboberfläche: den Sammler neu lesen lassen, seine Themen sehen, sie prüfen
# args: refresh <topic>...|--all | status | check | inspect | raw <topic>
# Front end of `hobnix live`, else of scripts/live_state.py (sys-only: plain tab separated lines, no ui.sh). Reads the state database (live_state.py db_read); refresh counts topics up. Test knobs: HS_STATE_DB, HS_STATE_DIR.
set -uo pipefail
here=$(dirname "$0")
# hobnix answers these in Rust (#1267) when the one there is knows the command; the python is the old code, for one release
bin=${HOBNIX_BIN:-$(command -v hobnix 2>/dev/null)}
if [ -n "$bin" ] && "$bin" live probe </dev/null >/dev/null 2>&1; then
  HS_SCRIPTS=$here exec "$bin" live "$@"
fi
exec python3 "$here/live_state.py" "$@"

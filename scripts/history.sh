#!/usr/bin/env bash
# help: the event log and the job records: where they are kept, the move into history.db and the way back
# help.de: das Ereignisprotokoll und die Auftragsdatensätze: wo sie liegen, der Umzug nach history.db und der Weg zurück
# args: status | move [--yes] | back [--yes] | housekeeping [--yes] | restore <history.db|state.db> [--from DIR]
# history.db keeps events, job records and their daily totals for years (ADR 0042); state.db keeps the measurements. `move` copies the old
# events and the finished job records into history.db (ids kept, nothing is removed from state.db or the job folder). `back` gives the events
# written to history.db after the move back to state.db. Neither changes the setting historyStore: `hs config set historyStore history|state`.
# `restore` puts a saved copy (hs backup makes them, in /var/lib/hs/backup-db of a restored snapshot) back as the live database after a typed
# confirmation; the services that use the files must be stopped first. `housekeeping` removes what is older than the age limits of history.db (settings historyDetailDays and historyMaxGB, plan 6.2); a daily timer
# runs it (hs-history-housekeeping), and it does nothing while historyStore is state. The work is `hobnix history status|move|back|housekeeping`. Test knobs: HOBNIX_BIN, HS_STATE_DIR, HS_JOBS_DIR, HS_SYSTEMCTL, HS_HISTORY_NOROOT, HS_HISTORY_STDIN (the typed name may come from a pipe).
set -euo pipefail
here=$(dirname "$0")
. "$here/lib/ui.sh"
bin=${HOBNIX_BIN:-hobnix}
yes=0
from=${HS_STATE_DIR:-/var/lib/hs}/backup-db
word=${1:-status}
shift || true
what=""
while [ $# -gt 0 ]; do
  case "$1" in
    --yes|-y) yes=1 ;;
    --from) [ $# -gt 1 ] || fail "$(t '--from needs a folder')"; from=$2; shift ;;
    history.db|state.db) [ "$word" = restore ] && [ -z "$what" ] && what=$1 || fail "$(t 'Unknown word: %s' "$1")" ;;
    *) fail "$(t 'Unknown option: %s (hs history status | move [--yes] | back [--yes] | housekeeping [--yes] | restore <history.db|state.db> [--from DIR])' "$1")" ;;
  esac
  shift
done

need_root() { [ "$(id -u)" = 0 ] || [ -n "${HS_HISTORY_NOROOT:-}" ] || fail "$(t 'This writes the history database: sudo hs history %s' "$word")"; }
# one tab separated line of the core: its field, or -
field() { awk -F'\t' -v key="$1" -v n="$2" '$1 == key { print $n; exit }' <<<"$report"; }
count() { local v=$1; [ "$v" = "-" ] && echo "-" || echo "$v"; }

# is a person here to answer? without a terminal the plan is shown and --yes is needed
approve() {
  [ "$yes" = 1 ] && return 0
  [ -t 0 ] && [ -t 1 ] || fail "$(t 'This changes the event log files: run it at a terminal or add --yes')"
  confirm "$1" || { note "$(t 'Nothing was changed.')"; exit 0; }
}

show_status() {
  report=$("$bin" history status) || fail "$(t 'Cannot read the history state')"
  step "$(t 'Event log and job records')"
  KV_WIDTH=22 kv 'Setting historyStore' "$(field store 2)"
  KV_WIDTH=22 kv 'state.db events' "$(field state 2) (newest $(field state 3))"
  KV_WIDTH=22 kv 'history.db events' "$(field history 2) (newest $(field history 3))"
  KV_WIDTH=22 kv 'Moved up to event id' "$(field moved 2)"
  KV_WIDTH=22 kv 'history.db job rows' "$(field jobs 2)"
}

case "$word" in
  status)
    show_status ;;
  move)
    need_root
    step "$(t 'Plan: move the event log and the job records into history.db')"
    note "$(t 'Copies the events (ids kept) and the finished job records. Nothing is removed from state.db or the job folder.')"
    note "$(t 'The setting historyStore is not changed.')"
    approve "$(t 'Copy now?')"
    result=$("$bin" history move) || fail "$(t 'The move failed; nothing was removed. Run it again: it continues where it stopped.')"
    report=$result
    ok "$(t '%s events copied' "$(field moved 2)")"
    ok "$(t 'Job records: %s new, %s already there, %s still running' "$(field jobs 2)" "$(field jobs 3)" "$(field jobs 4)")"
    [ "$(field jobs 5)" = 0 ] || warn "$(t '%s files in the job folder are no job record and were left as they are' "$(field jobs 5)")"
    note "$(t 'Next: hs config set historyStore history (the log is then written to history.db), hs history back and historyStore state undo it.')" ;;
  housekeeping)
    need_root
    step "$(t 'Plan: remove old history from history.db')"
    note "$(t 'Removes events and job details that are older than the age limits (settings historyDetailDays and historyMaxGB). Important events, daily totals, failed jobs and jobs that run are never removed.')"
    [ "${HS_CALLER:-}" = timer ] || approve "$(t 'Remove old history now?')"
    result=$("$bin" history housekeeping) || fail "$(t 'The housekeeping failed; see the line above. Check historyDetailDays and historyMaxGB.')"
    report=$result
    if [ "$(field skipped 1)" = skipped ]; then
      note "$(t 'Nothing to do: %s' "$(field skipped 2)")"
    else
      ok "$(t 'Removed: %s short-lived, %s raw, %s old normal events, details of %s jobs; %s more because of the storage limit' "$(field housekeeping 2)" "$(field housekeeping 3)" "$(field housekeeping 4)" "$(field housekeeping 5)" "$(field housekeeping 6)")"
      note "$(t 'history.db uses %s bytes' "$(field housekeeping 7)")"
    fi ;;
  back)
    need_root
    step "$(t 'Plan: give the events and the job records written to history.db back')"
    note "$(t 'Copies the events that were written to history.db after the move, with their ids, into state.db; renames <id>.json.moved back and writes the job files that only history.db has. history.db is not changed.')"
    note "$(t 'Needs historyStore set to state first: hs config set historyStore state')"
    approve "$(t 'Copy now?')"
    result=$("$bin" history back) || fail "$(t 'Nothing was copied. Is historyStore set to state, and did the move run?')"
    report=$result
    ok "$(t '%s events given back' "$(field returned 2)")"
    ok "$(t '%s job files renamed back, %s written from history.db' "$(field jobs 2)" "$(field jobs 3)")" ;;
  restore)
    need_root
    [ -n "$what" ] || fail "$(t 'Which database? hs history restore history.db | state.db [--from DIR]')"
    [ -f "$from/$what" ] || fail "$(t 'No copy at %s. Restore the host snapshot into a folder first (hs backup restore latest ... --to DIR), then --from DIR/var/lib/hs/backup-db' "$from/$what")"
    systemctl=${HS_SYSTEMCTL:-systemctl}
    busy=""
    for unit in hobnixd hs-web hobnix-web; do
      if "$systemctl" is-active --quiet "$unit.service" 2>/dev/null; then busy="$busy $unit"; fi
    done
    [ -z "$busy" ] || fail "$(t 'Stop these first, nothing else may use the files:%s (sudo systemctl stop ...; start them again afterwards)' "$busy")"
    step "$(t 'Plan: put the saved copy back as the live %s' "$what")"
    kv 'Copy' "$from/$what"
    note "$(t 'The copy is checked first: whole, WAL mode, the right tables, a schema of this release.')"
    note "$(t 'The file that is there now is not deleted: it is kept next to it as %s.before-restore-<time>.' "$what")"
    [ -t 0 ] || [ -n "${HS_HISTORY_STDIN:-}" ] || fail "$(t 'This replaces a database: run it at a terminal.')"
    confirm_name "$what" "the database" || fail "$(t 'Cancelled: nothing was changed.')"
    result=$("$bin" history restore "$what" "$from") || fail "$(t 'The copy was not put back; the live file is as it was. The line above says why.')"
    report=$result
    ok "$(t '%s is back (%s bytes)' "$what" "$(field restored 3)")"
    [ "$(field restored 4)" = "-" ] || note "$(t 'The file it replaced is kept: %s' "$(field restored 4)")"
    note "$(t 'Start the services again: sudo systemctl start hobnixd hs-web hobnix-web') " ;;
  *)
    fail "$(t 'Unknown word: %s (hs history status | move | back | housekeeping | restore)' "$word")" ;;
esac

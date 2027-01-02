# shellcheck shell=bash
# Background jobs: a long command runs as a transient systemd unit (hs-job-<slug>-<HHMM>).
# Sourced by hs.sh and by wizards that ask first and run the last step as a job.
#   hs_job <slug> <description> -- <command...>     starts it, prints the unit name
# HS_CALLER=job tells the script it was started this way (no questions). The unit notifies on
# failure (hs-notify-failure@) and on success (notify.sh). Look: hs job running, hs job log <unit>.
# hs_job_record ARGS...: the job record writer (docs/adr/0004-job-record.md). The Rust binary (hobnix job-record, HOBNIX_BIN or on PATH) does it
# unless HS_JOB_RECORD=python, there is no binary or it does not know `job-record --probe`; then scripts/job-record.py does, exactly as before. Same words, same output, same exit codes.
_hs_job_record_write() {
  # Decided once per shell: the binary must answer `job-record --probe`, an older build (after a git pull before the rebuild, or a rollback)
  # does not, and then the Python program writes the record as before.
  if [ -z "${_HS_JOB_RECORD_USE:-}" ]; then
    _HS_JOB_RECORD_USE=python
    if [ "${HS_JOB_RECORD:-}" != python ] && command -v "${HOBNIX_BIN:-hobnix}" >/dev/null 2>&1        && "${HOBNIX_BIN:-hobnix}" job-record --probe >/dev/null 2>&1; then _HS_JOB_RECORD_USE=rust; fi
  fi
  if [ "$_HS_JOB_RECORD_USE" = rust ]; then
    "${HOBNIX_BIN:-hobnix}" job-record "$@"
  else
    python3 "${BASH_SOURCE[0]%/*}/../job-record.py" "$@"
  fi
}

# _hs_job_record_write_or_python: error, result and skip are new in the Rust binary (#1192). A binary up to v0.12.0 answers the probe but rejects
# them (a git pull before hs rebuild, or a rollback): then the Python writer does the word. TODO(remove in the release after the one that ships #1192:
# ADR 0001, one release side by side): this fallback and its test in tests/job-record-rust.sh.
_hs_job_record_write_or_python() {
  _hs_job_record_write "$@" && return
  [ "$_HS_JOB_RECORD_USE" = rust ] || return 1
  python3 "${BASH_SOURCE[0]%/*}/../job-record.py" "$@"
}

# _hs_job_bump: count the change counter `reads:jobs-records` up (ADR 0005 rule 5) so the Jobs panel reads the list again; no log row. Best effort
# (HS_JOB_NOBUMP switches it off), at most once per second per shell, like the Python writer's own bump.
_hs_job_bump() {
  [ -z "${HS_JOB_NOBUMP:-}" ] || return 0
  local now=${EPOCHSECONDS:-$(date +%s)}
  [ "${_HS_JOB_BUMP_AT:-0}" != "$now" ] || return 0
  _HS_JOB_BUMP_AT=$now
  timeout 5 python3 "${BASH_SOURCE[0]%/*}/../state-db.py" topic-bump reads:jobs-records >/dev/null 2>&1 || true
}

# hs_poke_daemon: tell hobnixd (ADR 0041) that a job record changed, after each hs_job_record write: one datagram `jobs` through the
# hidden `hobnix poke`. Best effort and silent: without the daemon's socket or the binary nothing happens, and the daemon's 30 s look
# finds a lost poke. Never changes an exit code.
hs_poke_daemon() {
  [ -S "${HS_DAEMON_SOCKET:-/run/hobnixd/poke.sock}" ] || return 0
  "${HOBNIX_BIN:-hobnix}" poke jobs >/dev/null 2>&1 || true
}

# hs_job_record: the writer above plus the event log (docs/adr/0005-events.md rule 9): a transition writes job.<state> with the job id as
# subject, once it is in the record. One place for both writers. Best effort: a failed emit never changes the exit code or the output.
# finish on a record that ended already (cancelled stays cancelled) emits nothing; finish of a record with a stop request emits job.cancelled;
# request-cancel and stopped emit nothing here (jobs-change.sh emits job.cancelled when `stopped` ended the record).
# The row key of the job (HS_JOB_KEY, set by hs_job in the unit), as an event payload part. Only the characters a key may have; empty = none.
_hs_job_key_json() { [ -z "${HS_JOB_KEY:-}" ] || printf ',"key":"%s"' "$(printf %s "$HS_JOB_KEY" | tr -cd 'A-Za-z0-9 ._:/=@,+-')"; }
_hs_job_key_arg() { _HS_KEYARG=(); [ -z "${HS_JOB_KEY:-}" ] || _HS_KEYARG=(--payload "{\"key\":\"$(printf %s "$HS_JOB_KEY" | tr -cd 'A-Za-z0-9 ._:/=@,+-')\"}"); }

hs_job_record() {
  local cmd=${1:-} out rc=0 id=${2:-} line text
  case "$cmd" in
    new|run|wait|resume|finish|reconcile|uncancel) ;;
    skip)   # a job that found the same work running ends as skipped (exit 0)
      _hs_job_record_write_or_python "$@" || return $?
      [ "$_HS_JOB_RECORD_USE" != rust ] || _hs_job_bump
      hs_poke_daemon
      # shellcheck source=scripts/lib/event.sh
      . "${BASH_SOURCE[0]%/*}/event.sh" 2>/dev/null && { event_emit job.skipped "$id" "${3:-Already running}" || true; }
      return 0 ;;
    error|result) _hs_job_record_write_or_python "$@" || return $?; hs_poke_daemon; return 0 ;;   # ADR 0018; result: PLAN-app-lifecycle Q2
    # ADR 0038 JR18 (#1339 step 7): an older binary does not know them; `stopped` exits 1 when the record did not end (no change)
    request-cancel|stopped) _hs_job_record_write_or_python "$@" || return $?; hs_poke_daemon; return 0 ;;
    key) _hs_job_record_write "$@" || return $?; hs_poke_daemon; return 0 ;;
    step|progress)   # the Rust writer does not count the change counter up (the Python one does): done here, once per second at most
      _hs_job_record_write "$@" || return $?
      [ "$_HS_JOB_RECORD_USE" != rust ] || _hs_job_bump
      hs_poke_daemon
      return 0 ;;
    get|find-unit|cancelled) _hs_job_record_write "$@"; return ;;   # reads: no poke
    *) _hs_job_record_write "$@" || return $?; hs_poke_daemon; return 0 ;;
  esac
  local code="" cf="${HS_JOBS_DIR:-/var/lib/hs/jobs}/$id.code"   # the code of the refusal that ended the job (refuse_code, ADR 0028); gone on every finish path
  if [ "$cmd" = finish ] && [[ "$id" =~ ^[0-9]{8}-[0-9]{6}-[A-Za-z0-9-]+-[a-z]{4}$ ]] && [ -f "$cf" ] && [ ! -L "$cf" ]; then
    code=$(head -n1 "$cf" 2>/dev/null | tr -cd 'a-z0-9.-'); rm -f "$cf"
  fi
  local before="" requested=""
  if [ "$cmd" = finish ]; then
    before=$(_hs_job_record_write get "$id" 2>/dev/null) || before=""
    if grep -Eq '"state": *"skipped"' <<<"$before"; then
      return 0   # skipped stays skipped (exit 0): no job.ok, no second end
    fi
    if ! grep -Eq '"state": *"(queued|running|waiting)"' <<<"$before"; then
      _hs_job_record_write "$@"; return   # already ended (a cancel stays cancelled): no second event
    fi
    # ADR 0038 JR18: a stop was requested, so the job ends cancelled whatever its exit
    ! grep -q '"cancel": {' <<<"$before" || requested=yes
  fi
  out=$(_hs_job_record_write "$@") || rc=$?
  if [ "$rc" -ne 0 ] && [ "$cmd" = uncancel ] && [ "$_HS_JOB_RECORD_USE" = rust ]; then   # an older binary does not know it: the Python writer does
    out=$(python3 "${BASH_SOURCE[0]%/*}/../job-record.py" "$@") && rc=0
  fi
  [ -z "$out" ] || printf '%s
' "$out"
  [ "$rc" -eq 0 ] || return "$rc"
  hs_poke_daemon
  # shellcheck source=scripts/lib/event.sh
  . "${BASH_SOURCE[0]%/*}/event.sh" 2>/dev/null || return 0
  case "$cmd" in
    new)  event_emit job.queued "$out" "job queued" || true ;;
    run)  _hs_job_key_arg; event_emit job.running "$id" "job started" ${_HS_KEYARG[@]+"${_HS_KEYARG[@]}"} || true ;;
    wait)   # ADR 0018: the payload names the question key and its kind, never a label, a default or an answer
      local key="" qkind="" prevarg=""
      for line in "${@:3}"; do
        case "$prevarg" in --key) key=$line ;; --kind) qkind=$line ;; esac
        prevarg=$line
      done
      event_emit job.waiting "$id" "job waits for input" --payload "$(printf '{"key":"%s","kind":"%s"}' "${key//[^A-Za-z0-9._-]/}" "${qkind//[^a-z]/}")" || true ;;
    resume) event_emit job.resumed "$id" "job got its answer" || true ;;
    finish)
      if [ -n "$requested" ]; then event_emit job.cancelled "$id" "job stopped" || true
      elif [ "${3:-1}" = 0 ]; then _hs_job_key_arg; event_emit job.ok "$id" "job finished" ${_HS_KEYARG[@]+"${_HS_KEYARG[@]}"} || true
      else
        if [ -n "$code" ]; then
          _hs_job_record_write_or_python error "$id" --category exit --message "exit status ${3:-1}" --code "$code" >/dev/null 2>&1 || code=
        fi
        event_emit job.failed "$id" "job failed (exit ${3:-1})" --payload "{\"exit\":${3:-1}$(_hs_job_key_json)${code:+,\"code\":\"$code\"}}" || true
      fi ;;
    reconcile)
      while IFS=$'	' read -r line _ text; do
        [ -n "$line" ] || continue
        # a core start cut off before its unit ran ends failed, not interrupted (ADR 0038 step 8): the event says what the record
        # says, as the core runner's (rust/hobnix-core/src/runner/events.rs `unstarted`, no exit status, the key is not read)
        if grep -Eq '"state": *"failed"' <<<"$(_hs_job_record_write get "$line" 2>/dev/null)"; then
          event_emit job.failed "$line" "job could not be started" || true
        else
          event_emit job.interrupted "$line" "${text:-job} did not finish" || true
        fi
      done <<<"$out" ;;
    uncancel) ;;
  esac
  return 0
}

hs_job() {
  local slug=$1 desc=$2 unit here
  shift 3   # slug, description, --
  slug=$(printf '%s' "$slug" | tr -c 'A-Za-z0-9' '-' | sed -E 's/-+/-/g; s/^-//; s/-$//')   # a row path such as pool-<pool>-sync is no unit name
  # at most 60: a job id and a unit name the web interface accepts (scripts/web-serve.py), also for a share of 80 characters (the description keeps the name)
  slug=${slug:0:60}; slug=${slug%-}
  here=$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)
  unit=hs-job-$slug-$(date +%H%M%S)
  local extra=() kv
  local rec_extra=()   # HS_JOB_PARENT / HS_JOB_KIND (ADR 0018): a sub-job names its orchestration; only the caller that sets them gets them
  [ -z "${HS_JOB_PARENT:-}" ] || rec_extra+=(--parent "$HS_JOB_PARENT")
  [ -z "${HS_JOB_KIND:-}" ] || rec_extra+=(--kind "$HS_JOB_KIND")
  # HS_JOB_ENV: more environment for the job, one KEY=VALUE per line (recipe answers; a secret is never put here, it travels as a file)
  while IFS= read -r kv; do [[ "$kv" =~ ^[A-Za-z_][A-Za-z0-9_]*= ]] && extra+=(-E "$kv"); done <<<"${HS_JOB_ENV:-}"
  [ -z "${HS_DISK_PASSPHRASE_FILE:-}" ] || extra=(-E "HS_DISK_PASSPHRASE_FILE=$HS_DISK_PASSPHRASE_FILE")   # a path, not the secret
  [ -z "${HS_UNRAID_PASSPHRASE_FILE:-}" ] || extra+=(-E "HS_UNRAID_PASSPHRASE_FILE=$HS_UNRAID_PASSPHRASE_FILE")   # the Unraid passphrase of hs migrate unraid: a path too
  # job record (docs/adr/0004-job-record.md). JR20: no record, no normal change; a repair action runs and logs
  # (the caller marks it: HS_JOB_REPAIR=1 on its hs_job call; not passed into the unit)
  local src=cli errf werr='' jid=
  case "${HS_CALLER:-}" in web|ui) src=web ;; ext) src=extension ;; timer) src=timer ;; esac
  errf=$(mktemp 2>/dev/null) || errf=
  jid=$(hs_job_record new --slug "$slug" --desc "$desc" --unit "$unit" --source "$src" \
          --initiator "${HS_JOB_INITIATOR:-${HS_ACTOR:-${SUDO_USER:-${USER:-}}}}" ${rec_extra[@]+"${rec_extra[@]}"} 2>"${errf:-/dev/null}") || jid=
  if [ -n "$errf" ]; then
    werr=$(awk 'NF { l = $0 } END { print l }' "$errf" 2>/dev/null | tr -d '\r'); rm -f "$errf"
  fi
  if [ -z "$jid" ]; then
    werr=${werr:-the job record writer gave no job id}
    if [ "${HS_JOB_REPAIR:-}" != 1 ]; then
      # shellcheck source=scripts/lib/ui.sh
      ( . "${BASH_SOURCE[0]%/*}/ui.sh"; fail "$(t 'The job list cannot be saved (%s), so this change does not start. Free space or repair the system disk first; repair actions still run (hs unlock, hs update, hs rebuild, hs system rollback, hs system gc, hs disk ... recover, hs jobs reconcile).' "$werr")" ) >&2 || true   # fail exits: only the subshell
      return 1
    fi
    logger -t hs-job -p user.warning "repair action $desc runs without a job record: $werr" 2>/dev/null || true
  fi
  [ -z "$jid" ] || extra+=(-E "HS_JOB_ID=$jid")
  # the row key (web/src/jobkey.js): HS_JOB_KEY from the caller, else the description of a plain `hs ...` command without the leading "hs "; the web interface
  # follows the key of a job started in a terminal as well as one it started itself
  local jkey=${HS_JOB_KEY:-}
  [ -n "$jkey" ] || case "$desc" in "hs "*) jkey=${desc#hs } ;; esac
  if [ -n "$jkey" ]; then
    extra+=(-E "HS_JOB_KEY=$jkey")
    [ -z "$jid" ] || hs_job_record key "$jid" "$jkey" 2>/dev/null || true
  fi
  export HS_JOB_LAST_ID=$jid   # for a caller that runs hs_job in its own shell (the orchestrator follows its sub-job by it)
  [ -z "${HS_JOBS_DIR:-}" ] || extra+=(-E "HS_JOBS_DIR=$HS_JOBS_DIR")   # the unit writes to the same directory as hs_job
  [ -z "${HS_ASK_DIR:-}" ] || extra+=(-E "HS_ASK_DIR=$HS_ASK_DIR")   # the question folder of an orchestration (a path; ADR 0018)
  [ -z "${HS_RUN_DIR:-}" ] || extra+=(-E "HS_RUN_DIR=$HS_RUN_DIR")
  [ -z "${HS_ASK_TIMEOUT:-}" ] || extra+=(-E "HS_ASK_TIMEOUT=$HS_ASK_TIMEOUT")
  [ -z "${HOBNIX_BIN:-}" ] || extra+=(-E "HOBNIX_BIN=$HOBNIX_BIN")   # and with the same job record writer
  [ -z "${HS_JOB_RECORD:-}" ] || extra+=(-E "HS_JOB_RECORD=$HS_JOB_RECORD")
  systemd-run --quiet --unit="$unit" --description="$desc" \
    --property="OnFailure=hs-notify-failure@$unit.service" \
    -E HS_CALLER=job -E "HS_JOB_UNIT=$unit" -E HS_LANG=en -E "PATH=$PATH" ${extra[@]+"${extra[@]}"} \
    bash -c 'HS_JOB_PID=$$; export HS_JOB_PID   # refuse_code: only the job'"'"'s own script names the job'"'"'s code
             d=$1; shift   # $0 = scripts dir, $1 = description, the rest = the command
             . "$0/lib/job.sh"   # hs_job_record
             [ -z "${HS_JOB_ID:-}" ] || hs_job_record run "$HS_JOB_ID" 2>/dev/null || true
             "$@"; rc=$?
             [ -z "${HS_JOB_ID:-}" ] || hs_job_record finish "$HS_JOB_ID" "$rc" 2>/dev/null || true
             if [ "$rc" -ne 0 ] && [ -z "${HS_JOB_ID:-}" ]; then   # event log (docs/adr/0005-events.md): without a record nobody else writes job.failed; best effort
               . "$0/lib/event.sh"; event_emit job.failed "${HS_JOB_UNIT:-job}" "$d failed (exit $rc)" --payload "{\"exit\":$rc}" || true
             fi
             bash "$0/live.sh" refresh --all >/dev/null 2>&1 || true   # live state: read again (no-op without the capability)
             skipped=; [ -z "${HS_JOB_ID:-}" ] || ! hs_job_record get "$HS_JOB_ID" 2>/dev/null | grep -Eq "\"state\": *\"skipped\"" || skipped=1
             [ "$rc" -ne 0 ] || [ -n "$skipped" ] || bash "$0/notify.sh" --category ok hs "$d finished" >/dev/null 2>&1
             exit "$rc"' "$here" "$desc" "$@" || {
    [ -z "$jid" ] || hs_job_record finish "$jid" 1 2>/dev/null || true
    return 1
  }
  bash "$here/live.sh" refresh event:area.jobs >/dev/null 2>&1 || true   # live state: the job list shows the new job (no-op without the capability)
  printf '%s\n' "$unit"
}

# Helpers a job calls to report to its record; no-ops outside a job (HS_JOB_ID unset). Best effort.
#   hs_job_step N OF TEXT        hs_job_progress DONE TOTAL UNIT        hs_job_cancelled (0 = stop cleanly now)
hs_job_step() {
  [ -n "${HS_JOB_ID:-}" ] || return 0
  hs_job_record step "$HS_JOB_ID" "$1" "$2" "$3" 2>/dev/null || true
}
hs_job_progress() {
  [ -n "${HS_JOB_ID:-}" ] || return 0
  hs_job_record progress "$HS_JOB_ID" "$1" "$2" "$3" 2>/dev/null || true
}
# hs_job_cancelled: returns 0 when the job's record says cancelled, or a stop was requested (a long job polls it at a safe point and stops cleanly),
# 1 otherwise and always 1 outside a job.
hs_job_cancelled() {
  [ -n "${HS_JOB_ID:-}" ] || return 1
  hs_job_record cancelled "$HS_JOB_ID" 2>/dev/null
}

# hs_job_skip [MESSAGE]: this job found the same work already running; its record ends as skipped (exit 0, not a failure). The caller then
# returns 0. Outside a job it only returns 1, so the caller prints its own line.
hs_job_skip() {
  [ -n "${HS_JOB_ID:-}" ] || return 1
  hs_job_record skip "$HS_JOB_ID" "${1:-Already running}" 2>/dev/null
}

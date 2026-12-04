#!/usr/bin/env bash
# job-guard.sh: what an update, a rebuild or a rollback must not cut off (ADR 0038 JR19). Sourced after lib/ui.sh; prints nothing of
# its own except through ui.sh in job_guard_switch.
#   job_unit_risky <unit>    true for a shell job that changes disks (a pool change, a parity sync or scrub, setting up the backup disk,
#                            removing a kept folder): stopping it half way can leave a half-done change behind
#   job_guard_unsafe         one plain line per job that must not be cut off, nothing when none: the risky shell units, the core jobs
#                            in an `at-safe-point` or `never` step (hobnix job unsafe), a pool change that holds the pool-change lock. Fails
#                            closed: a core answer that cannot be read is a line too. A hobnix without `job unsafe` (an update from a
#                            release before it) or none at all refuses only while a core job has not ended (queued, running,
#                            waiting, or a record that cannot be read); a kept details file of an ended job does not count.
#   job_guard_reason         the same lines on one line, joined with "; " (for refuse_code); empty when none
#   job_guard_switch <verb>  refuses (ui.sh fail_fix, exit 1) while job_guard_unsafe names anything; there is no way past it
# Test knobs: HS_SYSTEMCTL, HOBNIX_BIN, HS_LOCK_ADMIN (lib/bulklock.sh), HS_JOBS_DIR.
# shellcheck source=scripts/lib/i18n.sh
declare -F t >/dev/null || . "${BASH_SOURCE[0]%/*}/i18n.sh"   # t, say (system-change.sh has no ui.sh)
# shellcheck source=scripts/lib/bulklock.sh
. "${BASH_SOURCE[0]%/*}/bulklock.sh"

job_unit_risky() {
  case "$1" in
    hs-job-pool-*|hs-job-system-sync-*|hs-job-system-scrub-*|hs-bulk-sync.service|hs-bulk-scrub.service|hs-job-backup-init*|hs-job-share-purge-*) return 0 ;;
  esac
  return 1
}

# whether a core job (one with a details file) has not ended: its record says queued, running or waiting, or cannot be read
_job_guard_core_jobs_exist() {
  local f record
  for f in "${HS_JOBS_DIR:-/var/lib/hs/jobs}"/*.details; do
    [ -e "$f" ] || continue
    record=${f%.details}.json
    [ -r "$record" ] || return 0
    grep -Eq '"state": *"(queued|running|waiting)"' "$record" && return 0
  done
  return 1
}

job_guard_unsafe() {
  local systemctl=${HS_SYSTEMCTL:-systemctl} bin=${HOBNIX_BIN:-hobnix} unit out err id operation
  while read -r unit; do
    [ -n "$unit" ] && job_unit_risky "$unit" && say "$(t '%s (a pool or parity change)' "$unit")"
  done < <("$systemctl" list-units 'hs-job-*.service' --state=active,activating --no-legend --no-pager 2>/dev/null | awk '{ print $1 }' || true)
  for unit in hs-bulk-sync.service hs-bulk-scrub.service; do
    case $("$systemctl" is-active "$unit" 2>/dev/null || true) in
      active|activating) say "$(t '%s (a pool or parity change)' "$unit")" ;;
    esac
  done
  # standard error apart: only standard output holds job lines; standard error only tells an old hobnix apart (it holds no secret)
  err=$(mktemp) || { say "$(t 'the steps of the running core jobs could not be read')"; return 0; }
  if ! command -v "$bin" >/dev/null 2>&1; then
    ! _job_guard_core_jobs_exist || say "$(t 'the steps of the running core jobs could not be read')"
  elif out=$("$bin" job unsafe 2>"$err"); then
    while IFS=$'\t' read -r id operation _; do
      [ -n "$id" ] && say "$(t 'core job %s (%s)' "$id" "$operation")"
    done <<<"$out"
  elif grep -Eq '^hobnix: (usage: |unknown subcommand: )' "$err"; then
    # a hobnix from before `job unsafe`
    ! _job_guard_core_jobs_exist || say "$(t 'the steps of the running core jobs could not be read')"
  else
    say "$(t 'the steps of the running core jobs could not be read')"
  fi
  rm -f "$err"
  [ ! -e "$bulk_admin" ] || say "$(t 'a pool change (hs manage-pool) holds the pool-change lock')"
  return 0
}

job_guard_reason() {
  job_guard_unsafe | awk 'NR > 1 { printf "; " } { printf "%s", $0 }'
}

job_guard_switch() {
  local reasons line
  reasons=$(job_guard_unsafe)
  [ -n "$reasons" ] || return 0
  warn "This must not be cut off:"
  while IFS= read -r line; do note "  $line"; done <<<"$reasons"
  fail_fix "$(t 'Not now: hs %s waits for these. Wait until they are done, or stop one first.' "$1")" "hs jobs"
}

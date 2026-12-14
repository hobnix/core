#!/usr/bin/env bash
# help: volumes attached to instances in the backup: which are in, left out or not covered; leave one out or put it back
# help.de: an Instanzen angehängte Volumes im Backup: welche drin, ausgelassen oder nicht abgedeckt sind; eines auslassen oder wieder aufnehmen
# args: status | run <repo> <password file> <host> | <pool>/<volume> on|off | restore <pool>/<volume> <snapshot|latest> <name|-> <yes 0|1> <repo option> <repo> --password-file <file>
#       | membership <pool>/<volume> (one sentence: is it in the backup; for `hs ct <ct> storage add`)
# A renderer: the hobnix program (rust/hobnix-core/src/backup_volumes) decides and does the work and prints tab separated lines;
# this script only turns them into sentences (ui.sh). `run` is called by backup.sh (its step is counted there). Test knobs: HOBNIX_BIN.
set -euo pipefail
. "$(dirname "$0")/lib/ui.sh"

bin=${HOBNIX_BIN:-}
[ -n "$bin" ] || bin=$(command -v hobnix 2>/dev/null || true)
have_bin() { [ -n "$bin" ] && [ -x "$bin" ]; }
missing_msg() { t 'The hobnix program is missing: volumes attached to instances were not backed up (hs rebuild installs it)'; }

problem_text() {   # <volume> <problem code>
  case "$2" in
    gone) t '%s: the volume is gone (no longer in Incus); leave it out with: hs backup volume %s off' "$1" "$1" ;;
    name-not-supported) t '%s: the name has characters the backup cannot use' "$1" ;;
    driver-not-supported) t '%s: this kind of storage pool is not supported yet (only zfs and dir)' "$1" ;;
    pool-unreadable) t '%s: the storage pool has no dataset name to read from' "$1" ;;
    snapshot-failed) t '%s: the Incus snapshot could not be made' "$1" ;;
    mount-failed) t '%s: the snapshot could not be mounted' "$1" ;;
    restic-failed) t '%s: restic failed' "$1" ;;
    incus-unreadable) t 'The Incus volumes could not be read: no volume was backed up' ;;
    list-unwritable) t 'The list of backed up volumes could not be written' ;;
    *) t '%s: failed (%s)' "$1" "$2" ;;
  esac
}

run_lines() {   # the lines of `hobnix backup-volumes run` on stdin, as sentences
  local kind v a b
  while IFS=$'\t' read -r kind v a b; do
    case "$kind" in
      none) note "$(t 'No volume is attached to an instance in the backup.')" ;;
      ok) ok "$(t '%s: backed up' "$v")" ;;
      failed) warn "$(problem_text "$v" "$a")" ;;
      leftover) warn "$(t '%s: could not clean up (%s); the next run removes it' "$v" "$a")" ;;
      skipped)
        if [ "$b" = block ] || [ "$b" = iso ]; then note "$(t '%s: a %s volume: not covered by the backup' "$v" "$b")"
        else note "$(t '%s: left out on purpose' "$v")"; fi ;;
    esac
  done
}

cmd_run() {   # never calls `step`: backup.sh counts the step; the exit is the program's own
  [ $# -eq 3 ] || fail "$(t 'Usage: backup-volumes.sh run <repo> <password file> <host>')"
  have_bin || { warn "$(missing_msg)"; return 1; }
  local rc=0
  set +e
  "$bin" backup-volumes run --repo "$1" --password-file "$2" --host "$3" | run_lines
  rc=${PIPESTATUS[0]}
  set -e
  return "$rc"
}

state_text() {   # <state word>
  case "$1" in
    in) t 'in the backup' ;;
    left-out) t 'left out' ;;
    not-covered) t 'not covered (block volume)' ;;
    missing) t 'missing: the volume is gone' ;;
    *) printf '%s' "$1" ;;
  esac
}

cmd_status() {   # always exit 0: a status never fails the caller
  step "$(t 'Volumes (leave one out: hs backup volume <pool>/<volume> off)')"
  have_bin || { warn "$(missing_msg)"; return 0; }
  local rows v state inst last
  rows=$("$bin" backup-volumes list 2>&1) || { warn "$(t 'The volumes could not be listed: %s' "${rows#hobnix: }")"; return 0; }
  [ -n "$rows" ] || { line "$(t '(none)')"; return 0; }
  { thead 'Volume' 'Backup' 'Instances' 'Last backup'
    while IFS=$'\t' read -r v state _ inst _ last _; do
      [ "$inst" != - ] || inst=$(t '(none)')
      [ "$last" = - ] || last=$(date -d "@$last" '+%Y-%m-%d %H:%M')
      printf '%s\t%s\t%s\t%s\n' "$v" "$(state_text "$state")" "$inst" "$last"
    done <<< "$rows"; } | table
}

cmd_set() {   # <pool>/<volume> on|off
  have_bin || fail "$(missing_msg)"
  local out err rc=0
  out=$("$bin" backup-volumes set "$1" "$2" 2>&1) || rc=$?
  if [ "$rc" = 2 ]; then fail "$(t 'No volume called %s' "$1")"; fi
  if [ "$rc" != 0 ]; then err=$(printf '%s\n' "$out" | grep '^hobnix: ' | tail -n 1 || true); fail "${err#hobnix: }"; fi
  if [ "$2" = on ]; then ok "$(t '%s: included in the backup' "$1")"; else ok "$(t '%s: left out of the backup' "$1")"; fi
}

restore_lines() {   # the lines of `hobnix backup-volumes restore` on stdin, as sentences
  local kind v a b
  while IFS=$'\t' read -r kind v a b; do
    case "$kind" in
      ok) ok "$(t '%s: restored into the new volume %s' "$v" "$a")" ;;
      failed)
        warn "$(t '%s: the restore failed at the step "%s"' "$v" "$a")"
        case "$b" in
          removed) note "$(t 'The new volume was empty or only partly filled, and it is removed again.')" ;;
          kept) note "$(t 'The new volume is kept (it could not be taken down cleanly or holds all files); look at it, then remove it with: incus storage volume delete <pool> <volume>')" ;;
        esac ;;
    esac
  done
}

# restore <pool>/<volume> <snapshot|latest> <new name|-> <yes 0|1> <repository options...>: a NEW volume, never an existing one
cmd_restore() {
  [ $# -ge 8 ] || fail "$(t 'Usage: hs backup volume <pool>/<volume> restore [<snapshot|latest>] [--as <new-name>] [--repo offsite]')"
  local id=$1 snap=$2 name=$3 yes=$4 out rc=0 line kind v sid when new pool
  shift 4
  have_bin || fail "$(missing_msg)"
  local plan_args=("$id" "$@")
  [ "$snap" = latest ] || plan_args+=(--snapshot "$snap")
  [ "$name" = - ] || plan_args+=(--as "$name")
  out=$("$bin" backup-volumes restore "${plan_args[@]}" --plan 2>&1) || rc=$?
  if [ "$rc" != 0 ]; then
    line=$(printf '%s\n' "$out" | grep '^hobnix: ' | tail -n 1 || true)
    fail "${line#hobnix: }"
  fi
  IFS=$'\t' read -r kind v sid when new pool <<< "$(printf '%s\n' "$out" | grep '^plan'$'\t' | head -n 1 || true)"
  [ "$kind" = plan ] || fail "$(t 'The restore plan could not be read.')"
  step "$(t 'Restore of %s into a new volume' "$id")"
  kv "$(t 'Backup')" "${sid:0:8}, $(date -d "@$when" '+%Y-%m-%d %H:%M')"
  kv "$(t 'New volume')" "$pool/$new"
  note "$(t 'The original volume and the instance it belongs to are not touched; nothing is written into an existing volume.')"
  note "$(t 'File owners are kept as numbers; check them before you attach the volume. Not tested on hardware yet.')"
  if [ "$yes" != 1 ]; then confirm_name "$new" "$(t 'the name of the new volume')" || fail "$(t 'cancelled')"; fi
  set +e
  "$bin" backup-volumes restore "$id" "$@" --snapshot "$sid" --as "$new" | restore_lines
  rc=${PIPESTATUS[0]}
  set -e
  [ "$rc" = 0 ] || exit "$rc"
  note "$(t 'Attach %s of pool %s to an instance with: hs ct <instance> storage add (hs help ct)' "$new" "$pool")"
}

cmd_membership() {   # <pool>/<volume>: say whether the volume is in the backup; says nothing when that cannot be found out
  have_bin || return 0
  local rows state
  rows=$("$bin" backup-volumes list 2>/dev/null) || return 0
  state=$(awk -F'\t' -v id="$1" '$1 == id { print $2 }' <<< "$rows")
  case "$state" in
    in) note "$(t '%s is in the backup (hs backup volume %s off leaves it out).' "$1" "$1")" ;;
    '') ;;
    *) note "$(t '%s is NOT in the backup. Put the instance in with: hs backup ct <name> on; or the volume with: hs backup volume %s on' "$1" "$1")" ;;
  esac
}

case "${1:-status}" in
  status) cmd_status ;;
  run) shift; cmd_run "$@" ;;
  restore) shift; cmd_restore "$@" ;;
  membership) [ $# -eq 2 ] || exit 0; cmd_membership "$2" ;;
  */*) [ $# -eq 2 ] && { [ "$2" = on ] || [ "$2" = off ]; } || fail "$(t 'Usage: hs backup volume <pool>/<volume> on|off')"; cmd_set "$1" "$2" ;;
  *) fail "$(t 'Usage: hs backup volumes | hs backup volume <pool>/<volume> on|off')" ;;
esac

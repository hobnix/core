# shellcheck shell=bash
# The lock of everything that touches the parity or the disk layout of /bulk (snapraid layout):
# parity sync, cache mover, share rename, and pool changes (hs pool bulk replace/remove).
# Sourced, not run:   . "$(dirname "$0")/lib/bulklock.sh"
#
#   bulk_lock_job [seconds]    a timer or normal job: take the lock. A pool change owns it for
#                              hours: then skip quietly (exit 0, no failure message). Otherwise
#                              wait for the other holder (the cache mover), then give up (exit 1).
#   bulk_lock_admin [seconds]  a pool change: take the lock for the rest of the run and leave a
#                              marker, so the jobs above skip instead of failing.
#   bulk_lock_wait <seconds>   wait for the lock; returns 1 when it stayed taken (the caller words the refusal).
#   bulk_paused                true while that pause is in force (bulk_paused_exit's test; for a caller that must refuse instead).
#   bulk_paused_exit           the health check paused the sync, scrub and cache mover (setting
#                              autoMitigate): skip quietly (exit 0) while the marker exists. A pool change is never paused
#                              (it is the cure); HS_IGNORE_PAUSE=1 runs a job anyway. The marker is in /run, so a reboot lifts it
#                              (the health check sets it again when the cause is still there). Lift: hs health resume.
# Re-entrance is bulk_lock_wait's alone: it exports HS_BULK_HELD=<fd>, and a script it starts that calls bulk_lock_wait does
# not wait for its own parent (what the variable claims is checked against the kernel). bulk_lock_job and bulk_lock_admin
# neither read nor set it: what is nested under them meets the lock like anybody else, and scripts rely on that (a sync
# started under a pool change syncs nothing). bulk-sync.sh started under bulk_lock_wait syncs under its parent's lock, but still not during the pause.
# One order (ADR 0038 JR10 and JR39): the storage lock comes first, then the instance locks of lib/ilock.sh. All three takes
# refuse (instance.lock-order) a process that holds an instance lock and not the storage lock.
# Test knobs: HS_LOCK, HS_LOCK_ADMIN, HS_BULK_PAUSE.

bulk_lock=${HS_LOCK:-/run/hs-bulk.lock}
bulk_admin=${HS_LOCK_ADMIN:-/run/hs-bulk.admin}
bulk_pause=${HS_BULK_PAUSE:-/run/hs-bulk.paused}

# lock_fd_mode <fd> <path> [pid]: does descriptor <fd> of this shell (or of process <pid>) hold a flock on <path>? Sets
# lock_fd_found to s or x. It only reads the kernel's record of that open file. Trying `flock -n` on the descriptor instead
# would convert the lock: that silently weakens an inherited exclusive lock, and a conversion that fails drops the lock.
lock_fd_mode() {
  local dir=/proc/${3:-self} tag kind mode IFS=$' \t\n'
  [[ $1 =~ ^[0-9]+$ ]] && [ "$dir/fd/$1" -ef "$2" ] && [ -r "$dir/fdinfo/$1" ] || return 1
  while read -r tag _ kind _ mode _; do
    [ "$tag" = lock: ] && [ "$kind" = FLOCK ] || continue
    case $mode in
      WRITE) lock_fd_found=x; return 0 ;;
      READ) lock_fd_found=s; return 0 ;;
    esac
  done <"$dir/fdinfo/$1"
  return 1
}

# true when this process has the lock through bulk_lock_wait, its own or a parent's
bulk_held() { [ -n "${HS_BULK_HELD:-}" ] && lock_fd_mode "$HS_BULK_HELD" "$bulk_lock" && [ "$lock_fd_found" = x ]; }

# true when any descriptor of this process holds the lock exclusively, its own or inherited, whichever call or script took it
bulk_in_hand() {
  local link
  for link in /proc/self/fd/*; do
    lock_fd_mode "${link##*/}" "$bulk_lock" && [ "$lock_fd_found" = x ] && return 0
  done
  return 1
}

bulk_lib=$(cd "${BASH_SOURCE[0]%/*}" && pwd)   # absolute: a script may have changed its folder by the time it takes the lock

# before every take, in the shell of the caller (a refusal writes the code of a job there). ilock.sh is loaded only when an instance
# lock is held, and a subshell finds that out first, so that a script that goes on keeps nothing of the load.
bulk_check_order() {
  [ -n "${HS_ILOCK_HELD:-}" ] || return 0
  ! bulk_in_hand || return 0
  if ! declare -F ilock_check_storage_order >/dev/null; then
    ( . "$bulk_lib/ilock.sh" && ilock_holds_any ) || return 0
    . "$bulk_lib/ilock.sh"
  fi
  ilock_check_storage_order
}

bulk_paused() { [ -e "$bulk_pause" ] && [ -z "${HS_IGNORE_PAUSE:-}" ]; }

bulk_paused_exit() {
  if bulk_paused; then
    echo "Paused by the health check because of a failing disk or pool (see: hs health). Nothing is done this time; lift the pause with: hs health resume"
    exit 0
  fi
}

bulk_lock_job() {
  bulk_paused_exit
  bulk_check_order
  exec 9>"$bulk_lock"
  if flock -n 9; then return 0; fi
  if [ -e "$bulk_admin" ]; then
    echo "A pool change (hs pool bulk) is running: nothing is synced this time."
    exit 0
  fi
  flock -w "${1:-1800}" 9 || { echo "Another job (the cache mover?) still holds the lock after ${1:-1800} seconds. Not syncing."; exit 1; }
}

bulk_lock_wait() {
  if bulk_held; then return 0; fi
  bulk_check_order
  exec 9>"$bulk_lock"
  flock -w "$1" 9 || return 1
  export HS_BULK_HELD=9
}

bulk_lock_admin() {
  bulk_check_order
  exec 9>"$bulk_lock"
  flock -w "${1:-60}" 9 || { echo "A parity sync or the cache mover is running. Try again in a few minutes."; exit 1; }
  : > "$bulk_admin"
  trap 'rm -f "$bulk_admin"' EXIT
}

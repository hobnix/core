#!/usr/bin/env bash
# The lock of one Incus instance, and the lock over all of them (ADR 0038 JR6 to JR15 and JR25).
# Sourced:  . "$(dirname "$0")/lib/ilock.sh"
#
#   ilock_hold [--wait S] [--try] <name>...        take the instances for the rest of this process (not in a subshell)
#   ilock [--wait S] [--try] <name>... -- <cmd>    take, run <cmd>, release what this call took
#   ilock_all_hold [--wait S] [--try]              take all instances (exclusive) for the rest of this process
#   ilock_all [--wait S] [--try] -- <cmd>          the same around one command
#   ilock_hold_for_switch                          update, rebuild, system rollback, package bundle: all instances, no wait, whole run
#   ilock_release_switch                           free what that call took, before the run ends (a blueprint, before its apps)
#   ilock_check_switch                             for a caller of those: refuse now when they would be refused; nothing is kept
#   ilock_require <incus arguments>                refuse unless every instance the arguments change is locked
#   ict <incus arguments>                          ilock_require, then incus
#   ilock_detach -- <cmd>                          run <cmd> without any lock descriptor: for what starts a long-lived process
# Run (for `bash -c` texts and other programs):
#   bash ilock.sh ict <incus arguments> | run [--wait S] <name>... -- <cmd> | hold [--wait S] <name>... -- <cmd> (replaces itself with <cmd>)
#
# Whoever holds an instance also holds the lock over all instances shared; whoever holds that one exclusive needs no other.
# A person is refused at once. A timer (HS_CALLER=timer) waits up to 1800 s, holding nothing while it waits, and ends quietly
# (exit 0) when a pool change is running. With --try a busy lock prints nothing: the call returns 75 and ilock_why says who.
# A process that already holds an instance lock never waits for another one ("late take"), so two holders cannot deadlock.
# Nested scripts inherit the lock descriptors and HS_ILOCK_HELD; an entry counts only when the kernel confirms that its
# descriptor holds that lock. The kernel lock is the ownership; the .holder files are only the names for refusals.
# Which instances a command changes is read by incus-targets.sh; this file does the locking.
# Test knobs: HS_ILOCK_DIR, HS_LOCK, HS_LOCK_ADMIN (bulklock.sh), HS_INCUS.

# shellcheck source=scripts/lib/bulklock.sh
. "${BASH_SOURCE[0]%/*}/bulklock.sh"        # lock_fd_mode, bulk_admin, bulk_lock
# shellcheck source=scripts/lib/incus-targets.sh
. "${BASH_SOURCE[0]%/*}/incus-targets.sh"   # ilock_targets, ilock_valid_name: which instances a command changes
declare -F refuse_code >/dev/null && declare -F note >/dev/null || . "${BASH_SOURCE[0]%/*}/ui.sh"

ilock_dir=${HS_ILOCK_DIR:-/run/hs/lock}
ilock_busy_status=75
ilock_timer_wait=1800
ilock_why=""

# ───────── names and files ─────────

ilock_check_name() {   # before any path is built from a name
  ilock_valid_name "$1" || refuse_code name.invalid "'${1//[[:cntrl:]]/?}' is not the name of an instance."
}

# a key is `all` (the lock over all instances) or an instance name; the files of the two never collide
ilock_file_all() { ilock_file=$ilock_dir/instance-all; }
ilock_file_of() { ilock_file=$ilock_dir/instance/$1; }

ilock_make_dirs() {
  [ ! -d "$ilock_dir/instance" ] || return 0
  # the parent (/run/hs) holds other things that others may read
  (umask 022; mkdir -p "${ilock_dir%/*}") && (umask 077; mkdir -p "$ilock_dir/instance") && chmod 700 "$ilock_dir" "$ilock_dir/instance" ||
    fail "The folder of the instance locks ($ilock_dir) cannot be made."
}

# ───────── what this process holds ─────────
# Reads HS_ILOCK_HELD (`all:<fd>:s|x` and `<name>:<fd>`), keeps what the kernel confirms and sets
# ilock_held_all ("", s or x) and ilock_held_names (" a b ").
ilock_load_held() {
  local entry key fd mode rest IFS=' '
  local -a entries=() kept=()
  ilock_held_all=""; ilock_held_names=" "
  read -r -a entries <<<"${HS_ILOCK_HELD:-}"
  for entry in ${entries[@]+"${entries[@]}"}; do
    IFS=: read -r key fd mode rest <<<"$entry"
    if [ -n "$mode" ]; then
      ilock_file_all
      [ "$key" = all ] && lock_fd_mode "$fd" "$ilock_file" || continue
      kept+=("all:$fd:$lock_fd_found")   # the kernel's mode, whatever the entry said
      [ "$ilock_held_all" = x ] || ilock_held_all=$lock_fd_found
    else
      ilock_valid_name "$key" || continue
      ilock_file_of "$key"
      lock_fd_mode "$fd" "$ilock_file" && [ "$lock_fd_found" = x ] || continue
      kept+=("$key:$fd")
      ilock_held_names+="$key "
    fi
  done
  export HS_ILOCK_HELD="${kept[*]}"
}

ilock_holds() {   # ilock_holds <name>, after ilock_load_held
  [ "$ilock_held_all" = x ] || { [ "$ilock_held_all" = s ] && [[ $ilock_held_names == *" $1 "* ]]; }
}

# ───────── who is in the way ─────────
ilock_write_holder() {   # ilock_write_holder <lock file>: pid, unit, job, what
  local pid=$BASHPID what=${ilock_what:-}   # read here: the subshell below has another BASHPID
  local tmp=$1.holder.$pid
  if [ -z "$what" ]; then
    what=${0##*/}
    if [ "$what" = run.sh ]; then what=${0%/*}; what="install of ${what##*/}"; fi
  fi
  # a label only: when it cannot be written, the refusal says "another command"
  (umask 077; printf '%s\t%s\t%s\t%s\n' "$pid" "${HS_JOB_UNIT:--}" "${HS_JOB_ID:--}" "${what//[[:cntrl:]]/ }" >"$tmp" &&
    mv -f "$tmp" "$1.holder") 2>/dev/null || rm -f "$tmp" 2>/dev/null || true
}

# Sets ilock_by to "<what> (job <unit>)" when the label of <lock file> is current: the process it names still holds that lock.
# Labels of commands that ended stay on disk, so an unchecked label could name the wrong job.
ilock_label() {
  local pid unit what link IFS=$'\t'
  ilock_by=""
  [ -r "$1.holder" ] || return 1
  read -r pid unit _ what <"$1.holder" || return 1
  [[ $pid =~ ^[0-9]+$ ]] || return 1
  for link in "/proc/$pid/fd"/*; do
    [ "$link" -ef "$1" ] && lock_fd_mode "${link##*/}" "$1" "$pid" || continue
    ilock_by=${what//[[:cntrl:]]/ }
    [ "$unit" = - ] || ilock_by+=" (job ${unit//[[:cntrl:]]/ })"
    return 0
  done
  return 1
}

ilock_why_instance() {   # the lock of one instance is taken
  ilock_file_of "$1"
  ilock_label "$ilock_file" || ilock_by="another command"
  ilock_why="'$1' is being changed by $ilock_by; try again when it is done."
}

ilock_why_all() {   # someone holds all instances
  ilock_file_all
  ilock_label "$ilock_file" || ilock_by="another command"
  ilock_why="all instances are being changed by $ilock_by; try again when it is done."
}

# all instances were wanted: name whoever holds all of them, else the first holder of a single one
ilock_why_anyone() {
  local file
  ilock_file_all
  if ilock_label "$ilock_file"; then ilock_why_all; return 0; fi
  for file in "$ilock_dir/instance"/*.holder; do
    file=${file%.holder}
    if ilock_label "$file"; then ilock_why_instance "${file##*/}"; return 0; fi
  done
  ilock_why="an instance is being changed by another command; try again when it is done."
}

# ───────── taking and releasing ─────────
ilock_open() {   # ilock_open <lock file> -s|-x: sets ilock_fd; 1 when it is taken
  local mask
  mask=$(umask)
  umask 077
  exec {ilock_fd}>>"$1" || fail "The lock file $1 cannot be opened."
  umask "$mask"
  flock -n "$2" "$ilock_fd" && return 0
  exec {ilock_fd}>&-
  return 1
}

# One attempt without waiting: all of it or nothing. The entries taken go to ilock_new.
ilock_attempt() {   # ilock_attempt shared|exclusive <name>...
  local mode=$1 name
  shift
  ilock_new=()
  ilock_file_all
  if [ "$mode" = exclusive ]; then
    ilock_open "$ilock_file" -x || { ilock_why_anyone; return 1; }
    ilock_new=("all:$ilock_fd:x")
    return 0
  fi
  # every take has a shared hold of its own: releasing an outer take cannot leave an inner one without it
  ilock_open "$ilock_file" -s || { ilock_why_all; return 1; }
  ilock_new=("all:$ilock_fd:s")
  for name in "$@"; do
    ilock_file_of "$name"
    if ! ilock_open "$ilock_file" -x; then
      ilock_close ${ilock_new[@]+"${ilock_new[@]}"}
      ilock_new=()
      ilock_why_instance "$name"
      return 1
    fi
    ilock_new+=("$name:$ilock_fd")
  done
}

ilock_close() {   # ilock_close <entry>...: close the descriptors; only ever of locks this level opened
  local entry fd
  for entry in "$@"; do
    fd=${entry#*:}; fd=${fd%%:*}
    exec {fd}>&-
  done
}

ilock_file_of_entry() {
  case $1 in
    all:*:*) ilock_file_all ;;
    *) ilock_file_of "${1%%:*}" ;;
  esac
}

ilock_register() {   # tell nested scripts about ilock_new, and label the locks
  local entry IFS=' '
  export HS_ILOCK_HELD="${HS_ILOCK_HELD:+$HS_ILOCK_HELD }${ilock_new[*]}"
  for entry in ${ilock_new[@]+"${ilock_new[@]}"}; do
    [[ $entry != all:*:s ]] || continue   # many hold it shared: no one name for it
    ilock_file_of_entry "$entry"
    ilock_write_holder "$ilock_file"
  done
}

ilock_release() {   # ilock_release <entry>...: newest first, the label goes while the lock is still held
  local entry k pid held IFS=' '
  for ((k = $#; k > 0; k--)); do
    entry=${!k}
    ilock_file_of_entry "$entry"
    if [ -r "$ilock_file.holder" ] && IFS=$'\t' read -r pid _ <"$ilock_file.holder" && [ "$pid" = "$BASHPID" ] &&
       [[ $entry != all:*:s ]]; then
      rm -f "$ilock_file.holder"
    fi
    ilock_close "$entry"
    held=" ${HS_ILOCK_HELD:-} "
    held=${held/" $entry "/ }
    held=${held# }
    export HS_ILOCK_HELD="${held% }"
  done
}

# The names still to take, sorted, into ilock_wanted. Returns 1 when nothing at all is to be taken.
ilock_missing() {
  local name
  local -a missing=()
  ilock_wanted=()
  [ "$ilock_held_all" != x ] || return 1
  for name in "$@"; do ilock_holds "$name" || missing+=("$name"); done
  if [ ${#missing[@]} -gt 0 ]; then
    mapfile -t ilock_wanted < <(printf '%s\n' "${missing[@]}" | LC_ALL=C sort -u)
  else
    [ -z "$ilock_held_all" ] || return 1
  fi
}

# Takes what is not held yet. 0: held now, the new entries are in ilock_new. 1: busy, ilock_why says who;
# ilock_late and ilock_skip say how a refusal has to treat it.
ilock_take() {   # ilock_take shared|exclusive <name>...
  local mode=$1 wait deadline holds_something=false
  shift
  ilock_new=(); ilock_why=""; ilock_late=false; ilock_skip=false
  ilock_load_held
  [ -z "$ilock_held_all" ] && [ "$ilock_held_names" = " " ] || holds_something=true

  if [ "$mode" = exclusive ]; then
    [ "$ilock_held_all" != x ] || return 0
    # flock cannot turn shared into exclusive in one step, and two holders trying it would wait for each other
    if $holds_something; then ilock_refuse_upgrade; fi
    set --
  else
    ilock_missing "$@" || return 0
    set -- ${ilock_wanted[@]+"${ilock_wanted[@]}"}
  fi

  command -v flock >/dev/null || fail "flock is missing: no instance can be locked."
  ilock_make_dirs
  wait=${ilock_opt_wait:-}
  if [ -z "$wait" ]; then
    wait=0
    [ "${HS_CALLER:-}" != timer ] || wait=$ilock_timer_wait
  fi
  if $holds_something; then ilock_late=true; wait=0; fi
  deadline=$((SECONDS + wait))
  until ilock_attempt "$mode" "$@"; do
    if ! $ilock_late && [ "${HS_CALLER:-}" = timer ] && [ -e "$bulk_admin" ]; then ilock_skip=true; return 1; fi
    [ "$SECONDS" -lt "$deadline" ] || return 1
    sleep 1
  done
  ilock_register
}

ilock_refuse_upgrade() {
  local held=${ilock_held_names# }
  held=${held%% *}
  refuse_code instance.lock-order "${0##*/} needs all instances while it already holds '${held:-the shared lock}'."
}

# The other half of the order (JR10, JR39), asked by lib/bulklock.sh before a process without the storage lock takes it
ilock_holds_any() {   # after nothing: does this process hold an instance lock, or the lock over all?
  ilock_load_held
  [ -n "$ilock_held_all" ] || [ "$ilock_held_names" != " " ]
}

ilock_check_storage_order() {
  local held
  ilock_holds_any || return 0
  held=${ilock_held_names# }
  held=${held%% *}
  [ -z "$held" ] || held="'$held'"
  refuse_code instance.lock-order "${0##*/} asks for the storage lock while it already holds ${held:-the lock over all instances}: the storage lock comes first."
}

# what a busy lock means for the caller: status 75 with --try, else the end of the command
ilock_busy() {
  if $ilock_opt_try; then return "$ilock_busy_status"; fi
  if $ilock_late; then
    refuse_code instance.lock-order "${0##*/} may not wait for another instance lock while it holds one: $ilock_why"
  fi
  if $ilock_skip; then
    note "A pool change is running: nothing is changed this time."
    exit 0
  fi
  refuse_code instance.busy "$ilock_why"
}

ilock_refuse_subshell() {
  [ "$BASHPID" = "$$" ] ||
    refuse_code instance.lock-subshell "A lock taken in a subshell, a pipe or a background step would be gone when it ends: take it in the script itself."
}

# ───────── the public calls ─────────
# ilock_parse names|none command|hold <arguments>: sets ilock_opt_wait, ilock_opt_try, ilock_names and ilock_cmd
ilock_parse() {
  local takes=$1 form=$2 name
  shift 2
  ilock_opt_wait=""; ilock_opt_try=false; ilock_names=(); ilock_cmd=()
  while [ $# -gt 0 ]; do
    case $1 in
      --wait) [ $# -ge 2 ] && [[ $2 =~ ^[0-9]+$ ]] || fail "ilock: --wait needs a number of seconds."
              ilock_opt_wait=$2; shift 2 ;;
      --try) ilock_opt_try=true; shift ;;
      --) break ;;
      *) ilock_check_name "$1"; ilock_names+=("$1"); shift ;;
    esac
  done
  if [ "$form" = command ]; then
    [ $# -ge 2 ] || fail "ilock: a command after -- is missing."
    shift
    ilock_cmd=("$@")
  else
    [ $# -eq 0 ] || fail "ilock: this call takes no command."
  fi
  if [ "$takes" = names ]; then
    [ ${#ilock_names[@]} -gt 0 ] || fail "ilock: no instance is named."
  else
    [ ${#ilock_names[@]} -eq 0 ] || fail "ilock: the lock over all instances takes no names."
  fi
}

ilock_hold() {
  ilock_refuse_subshell
  ilock_parse names hold "$@"
  ilock_take shared "${ilock_names[@]}" || ilock_busy
}

ilock_all_hold() {
  ilock_refuse_subshell
  ilock_parse none hold "$@"
  ilock_take exclusive || ilock_busy
}

# Update, rebuild and system rollback (ADR 0038 JR26, JR30), the package bundle and a blueprint (JR33): all instances, exclusive,
# without waiting, held to the end of the run unless ilock_release_switch frees it, so no instance is changed through Hobnix
# meanwhile. A person reads one failure line; a job gets the refusal lines, so that its record has the code.
ilock_switch_held=()
ilock_hold_for_switch() {
  refuse_terminal() { [ -n "${HS_JOB_ID:-}" ] || fail "$1"; }   # refuse_code (lib/refuse-code.sh)
  ilock_all_hold --wait 0
  unset -f refuse_terminal
  ilock_switch_held=(${ilock_new[@]+"${ilock_new[@]}"})   # nothing when a parent holds it: then it is not this script's to free
}

# The descriptor is closed, not unlocked: a process started meanwhile that still runs and inherited it would keep the lock
# (start such a process with ilock_detach).
ilock_release_switch() {
  ilock_refuse_subshell
  ilock_release ${ilock_switch_held[@]+"${ilock_switch_held[@]}"}
  ilock_switch_held=()
}

# For what changes something and only then starts one of those, as a step or as a job (ADR 0038 N3, JR11): refused to the caller
# now, with the refusal lines, before the first change. Nothing is kept: the run takes the lock itself, so another command can
# still take an instance in between.
ilock_check_switch() { ilock_all --wait 0 -- true; }

# Runs ilock_cmd and releases ilock_new. No `||` around the command: that would switch off `set -e` inside it.
ilock_run_and_release() {
  local rc
  local -a mine=(${ilock_new[@]+"${ilock_new[@]}"}) argv=("${ilock_cmd[@]}")   # a nested call overwrites the globals
  "${argv[@]}"
  rc=$?
  ilock_release ${mine[@]+"${mine[@]}"}
  return "$rc"
}

ilock() {
  ilock_parse names command "$@"
  ilock_take shared "${ilock_names[@]}" || { ilock_busy; return $?; }
  ilock_run_and_release
}

ilock_all() {
  ilock_parse none command "$@"
  ilock_take exclusive || { ilock_busy; return $?; }
  ilock_run_and_release
}

# Closes, in this shell, every descriptor of an instance lock or of the storage lock, however it got here.
ilock_close_every_lock_fd() {
  local link fd file
  [ -d /proc/self/fd ] || fail "ilock_detach: /proc is missing, so the lock descriptors cannot be found."
  for link in /proc/self/fd/*; do
    fd=${link##*/}
    [ "$fd" -gt 2 ] || continue
    for file in "$ilock_dir/instance-all" "$ilock_dir/instance"/* "$bulk_lock"; do
      if [ "$link" -ef "$file" ]; then exec {fd}>&-; break; fi
    done
  done
}

# a long-lived process that inherits a lock descriptor keeps the lock as long as it lives
ilock_detach() {
  [ "${1:-}" = -- ] && [ $# -ge 2 ] || fail "ilock_detach: use ilock_detach -- <command>."
  shift
  (
    ilock_close_every_lock_fd   # closed, not unlocked: the parent keeps its locks
    # HS_BULK_LOCKED: bulk-sync.sh and cache-mover.sh believe it without a check and would skip the storage lock
    unset HS_ILOCK_HELD HS_BULK_HELD HS_BULK_LOCKED HS_ILOCK_VIA
    "$@"
  )
}

# ───────── the check before a change ─────────
ilock_require() {
  local name
  ilock_targets "$@" || refuse_code instance.lock-missing "$(ilock_targets_reason) It was not run."
  ilock_load_held
  if ilock_changes_all && [ "$ilock_held_all" != x ]; then
    refuse_code instance.lock-missing "This command changes more than one named instance and the lock over all instances is not held. It was not run."
  fi
  for name in ${ilock_targets_found[@]+"${ilock_targets_found[@]}"}; do
    ilock_holds "$name" || refuse_code instance.lock-missing "'$name' is not locked, so the command that changes it was not run."
  done
}

ict() {
  ilock_require "$@"
  HS_ILOCK_VIA=1 "${HS_INCUS:-incus}" "$@"
}

# ───────── run as a program ─────────
ilock_program_name() {   # the name for the label: of `bash script.sh ...` it is the script
  if [ "${1##*/}" = bash ] && [ $# -gt 1 ] && [[ $2 != -* ]]; then shift; fi
  echo "${1##*/}"
}

ilock_main() {
  local verb=${1:-}
  [ $# -eq 0 ] || shift
  case $verb in
    ict) ict "$@" ;;
    run|hold)
      ilock_parse names command "$@"
      ilock_what=$(ilock_program_name "${ilock_cmd[@]}")
      ilock_take shared "${ilock_names[@]}" || { ilock_busy; return $?; }
      if [ "$verb" = hold ]; then exec "${ilock_cmd[@]}"; fi
      ilock_run_and_release ;;
    *) fail "usage: ilock.sh ict <incus arguments> | run|hold [--wait S] <name>... -- <command>" ;;
  esac
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  set -uo pipefail
  ilock_main "$@"
fi

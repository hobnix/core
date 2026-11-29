#!/usr/bin/env bash
# The lock of one Incus instance, and the lock over all of them (ADR 0038 JR6 to JR15 and JR25).
# Sourced:  . "$(dirname "$0")/lib/ilock.sh"
#
#   ilock_hold [--wait S] [--try] <name>...        take the instances for the rest of this process (not in a subshell)
#   ilock [--wait S] [--try] <name>... -- <cmd>    take, run <cmd>, release what this call took
#   ilock_all_hold [--wait S] [--try]              take all instances (exclusive) for the rest of this process
#   ilock_all [--wait S] [--try] -- <cmd>          the same around one command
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
# Test knobs: HS_ILOCK_DIR, HS_LOCK, HS_LOCK_ADMIN (bulklock.sh), HS_INCUS.

. "${BASH_SOURCE[0]%/*}/bulklock.sh"   # lock_fd_mode, bulk_admin, bulk_lock
declare -F refuse_code >/dev/null && declare -F note >/dev/null || . "${BASH_SOURCE[0]%/*}/ui.sh"

ilock_dir=${HS_ILOCK_DIR:-/run/hs/lock}
ilock_busy_status=75
ilock_timer_wait=1800
ilock_why=""

# ───────── names and files ─────────
ilock_valid_name() { local LC_ALL=C; [[ $1 =~ ^[A-Za-z0-9][A-Za-z0-9-]{0,62}$ ]]; }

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
  if ilock_label "$ilock_file"; then ilock_why_all; return; fi
  for file in "$ilock_dir/instance"/*.holder; do
    file=${file%.holder}
    if ilock_label "$file"; then ilock_why_instance "${file##*/}"; return; fi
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

# Runs ilock_cmd and releases ilock_new. No `||` around the command: that would switch off `set -e` inside it.
ilock_run_and_release() {
  local rc
  local -a mine=(${ilock_new[@]+"${ilock_new[@]}"}) cmd=("${ilock_cmd[@]}")   # a nested call overwrites the globals
  "${cmd[@]}"
  rc=$?
  ilock_release ${mine[@]+"${mine[@]}"}
  return "$rc"
}

ilock() {
  ilock_parse names command "$@"
  ilock_take shared "${ilock_names[@]}" || { ilock_busy; return; }
  ilock_run_and_release
}

ilock_all() {
  ilock_parse none command "$@"
  ilock_take exclusive || { ilock_busy; return; }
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
    unset HS_ILOCK_HELD HS_BULK_HELD HS_ILOCK_VIA
    "$@"
  )
}

# ───────── what a command changes ─────────
# ilock_targets <incus arguments>: sets ilock_target_all and ilock_targets_found. Returns 1, with ilock_why, when it cannot
# tell. What counts as a change is the definition of scripts/dev/instance_lock_scan.py (#1339). A form that is not known here
# is refused: guessing "changes nothing" would run a change without its lock.
ilock_targets() {
  ilock_target_all=false; ilock_targets_found=(); ilock_why=""
  ilock_args=("$@")
  ilock_skip_global_options || return 1
  [ ${#ilock_args[@]} -gt 0 ] || { ilock_undecided "no subcommand"; return 1; }
  local verb=${ilock_args[0]}
  set -- "${ilock_args[@]:1}"
  case $verb in
    start)                      ilock_every_operand "$verb" "--stateless --console" "" "$@" ;;
    stop)                       ilock_every_operand "$verb" "-f --force --stateful --console" "--timeout" "$@" ;;
    restart)                    ilock_every_operand "$verb" "-f --force --console" "--timeout" "$@" ;;
    delete|rm)                  ilock_every_operand "$verb" "-f --force -i --interactive" "" "$@" ;;
    pause|resume|freeze|unfreeze) ilock_every_operand "$verb" "" "" "$@" ;;
    init|create|launch)         ilock_targets_create "$verb" "$@" ;;
    copy|cp|move|mv|rename)     ilock_targets_copy "$verb" "$@" ;;
    restore)                    ilock_first_operand "$verb" 1 "--stateful" "" "$@" ;;
    rebuild)                    ilock_targets_rebuild "$@" ;;
    publish)                    ilock_targets_publish "$@" ;;
    import)                     ilock_targets_import "$@" ;;
    snapshot)                   ilock_targets_snapshot "$@" ;;
    config)                     ilock_targets_config "$@" ;;
    profile)                    ilock_targets_profile "$@" ;;
    storage)                    ilock_targets_storage "$@" ;;
    network)                    ilock_targets_network "$@" ;;
    admin)                      ilock_targets_admin "$@" ;;
    query)                      ilock_targets_query "$@" ;;
    exec)                       ilock_targets_exec "$@" ;;
    list|ls|info|export|file|image|monitor|version|help|warning|operation|top|console) ;;
    *) ilock_undecided "$verb" ;;
  esac
}

# the refusal names words of the command, never its values: a setting may be a secret
ilock_undecided() {
  ilock_why="It cannot be told which instance 'incus ${1//[[:cntrl:]]/?}' changes."
  return 1
}

ilock_add_target() {   # ilock_add_target <verb> <name>
  ilock_valid_name "$2" || { ilock_undecided "$1"; return 1; }
  ilock_targets_found+=("$2")
}

ilock_skip_global_options() {
  while [ ${#ilock_args[@]} -gt 0 ]; do
    case ${ilock_args[0]} in
      --project)
        [ ${#ilock_args[@]} -ge 2 ] || { ilock_undecided "--project"; return 1; }
        ilock_args=("${ilock_args[@]:2}") ;;
      --project=*|-q|--quiet|-v|--verbose|-d|--debug|--force-local) ilock_args=("${ilock_args[@]:1}") ;;
      -*) ilock_undecided "${ilock_args[0]%%=*}"; return 1 ;;
      *) return 0 ;;
    esac
  done
}

# Splits arguments into operands (ilock_ops) and options (ilock_seen, " -f --empty "). An unknown option is an error, because
# it is unknown whether the next word is its value. <want> > 0 stops after that many operands (what follows may be any value).
ilock_operands() {   # ilock_operands <want> <flags> <options with a value> <argument>...
  local want=$1 flags=" $2 -q --quiet --verbose --debug --force-local " valued=" $3 --project " word name
  shift 3
  ilock_ops=(); ilock_seen=" "
  while [ $# -gt 0 ]; do
    word=$1; shift
    case $word in
      --) ilock_ops+=("$@"); return 0 ;;
      -?*)
        name=${word%%=*}
        if [[ $valued == *" $name "* ]]; then
          ilock_seen+="$name "
          [ "$word" != "$name" ] || { [ $# -gt 0 ] || return 1; shift; }
        elif [[ $flags == *" $name "* ]] && { [ "$word" = "$name" ] || [[ $name == --* ]]; }; then
          ilock_seen+="$name "
        else
          return 1
        fi ;;
      *)
        ilock_ops+=("$word")
        [ "$want" -eq 0 ] || [ ${#ilock_ops[@]} -lt "$want" ] || return 0 ;;
    esac
  done
}

ilock_every_operand() {   # ilock_every_operand <verb> <flags> <valued> <argument>...: each operand is an instance; --all is all of them
  local verb=$1 flags=$2 valued=$3 name
  shift 3
  ilock_operands 0 "$flags --all" "$valued" "$@" || { ilock_undecided "$verb"; return 1; }
  if [[ $ilock_seen == *" --all "* ]]; then ilock_target_all=true; return 0; fi
  [ ${#ilock_ops[@]} -gt 0 ] || { ilock_undecided "$verb"; return 1; }
  for name in "${ilock_ops[@]}"; do ilock_add_target "$verb" "$name" || return 1; done
}

ilock_first_operand() {   # ilock_first_operand <verb> <position of the instance> <flags> <valued> <argument>...
  local verb=$1 at=$2 flags=$3 valued=$4
  shift 4
  ilock_operands "$at" "$flags" "$valued" "$@" && [ ${#ilock_ops[@]} -ge "$at" ] || { ilock_undecided "$verb"; return 1; }
  ilock_add_target "$verb" "${ilock_ops[at-1]}"
}

# init <image> <name>, or init --empty <name>. Without a name Incus makes one up.
ilock_targets_create() {
  local verb=$1 at=1
  shift
  ilock_operands 0 "--empty --vm --no-profiles -e --ephemeral --console" \
    "-c --config -d --device -n --network -p --profile -s --storage -t --type --target --description" "$@" ||
    { ilock_undecided "$verb"; return 1; }
  [[ $ilock_seen == *" --empty "* ]] || at=2
  [ ${#ilock_ops[@]} -eq "$at" ] || { ilock_undecided "$verb"; return 1; }
  ilock_add_target "$verb" "${ilock_ops[at-1]}"
}

# both names; `copy a/snapshot b` reads a; `move a --storage p` has one name
ilock_targets_copy() {
  local verb=$1 source
  shift
  ilock_operands 0 "--instance-only --stateless --stateful -e --ephemeral --no-profiles --allow-inconsistent --refresh" \
    "-c --config -d --device -p --profile -s --storage --mode --target --target-project" "$@" ||
    { ilock_undecided "$verb"; return 1; }
  case $verb:${#ilock_ops[@]} in
    *:2) ;;
    move:1|mv:1) [[ $ilock_seen =~ \ (-s|--storage|--target|--target-project)\  ]] || { ilock_undecided "$verb"; return 1; } ;;
    *) ilock_undecided "$verb"; return 1 ;;
  esac
  source=${ilock_ops[0]}
  case $verb:$source in
    copy:*/*/*|cp:*/*/*) ;;
    copy:*/?*|cp:*/?*) source=${source%/*} ;;
  esac
  ilock_add_target "$verb" "$source" || return 1
  [ ${#ilock_ops[@]} -eq 1 ] || ilock_add_target "$verb" "${ilock_ops[1]}"
}

# rebuild <image> <instance>, or rebuild <instance> --empty
ilock_targets_rebuild() {
  local at=2
  ilock_operands 0 "--empty -f --force" "" "$@" || { ilock_undecided rebuild; return 1; }
  [[ $ilock_seen != *" --empty "* ]] || at=1
  [ ${#ilock_ops[@]} -eq "$at" ] || { ilock_undecided rebuild; return 1; }
  ilock_add_target rebuild "${ilock_ops[at-1]}"
}

ilock_targets_publish() {   # publish <instance>[/<snapshot>] [<remote>:] [key=value...]
  local source
  ilock_operands 1 "--public -f --force --reuse" "--alias --compression --expire --format" "$@" &&
    [ ${#ilock_ops[@]} -eq 1 ] || { ilock_undecided publish; return 1; }
  source=${ilock_ops[0]}
  case $source in
    */*/*) ;;
    */?*) source=${source%/*} ;;
  esac
  ilock_add_target publish "$source"
}

ilock_targets_import() {   # import <file> [<name>]: without the name the file decides it
  ilock_operands 0 "" "-s --storage -d --device" "$@" && [ ${#ilock_ops[@]} -eq 2 ] || { ilock_undecided import; return 1; }
  ilock_add_target import "${ilock_ops[1]}"
}

# The second word of `incus config ...` and the like; ilock_args keeps what follows it.
ilock_subcommand() {
  ilock_args=("$@")
  ilock_skip_global_options || return 1
  ilock_sub=${ilock_args[0]:-}
  ilock_args=("${ilock_args[@]:1}")
}

ilock_targets_snapshot() {
  ilock_subcommand "$@" || return 1
  case $ilock_sub in
    create|delete|rm|restore|rename)
      ilock_first_operand "snapshot $ilock_sub" 1 "--stateful --reuse --no-expiry -i --interactive" "--expiry" \
        ${ilock_args[@]+"${ilock_args[@]}"} ;;
    list|ls|show|info) ;;
    *) ilock_undecided "snapshot $ilock_sub" ;;
  esac
}

ilock_server_key() { local LC_ALL=C; [[ $1 =~ ^[a-z][a-z0-9_]*(\.[A-Za-z0-9_-]+)+$ ]]; }

ilock_targets_config() {
  ilock_subcommand "$@" || return 1
  case $ilock_sub in
    set|unset)
      ilock_operands 1 "-p --property" "--target" ${ilock_args[@]+"${ilock_args[@]}"} && [ ${#ilock_ops[@]} -eq 1 ] ||
        { ilock_undecided "config $ilock_sub"; return 1; }
      # an instance name has no dot: a dotted key is a setting of the server
      ilock_server_key "${ilock_ops[0]%%=*}" || ilock_add_target "config $ilock_sub" "${ilock_ops[0]}" ;;
    edit) ilock_first_operand "config edit" 1 "" "--target" ${ilock_args[@]+"${ilock_args[@]}"} ;;
    device) ilock_targets_config_device ${ilock_args[@]+"${ilock_args[@]}"} ;;
    show|get|metadata|trust)
      [ "$ilock_sub" != metadata ] || [ "${ilock_args[0]:-}" = show ] || ilock_undecided "config metadata" ;;
    *) ilock_undecided "config $ilock_sub" ;;
  esac
}

ilock_targets_config_device() {
  ilock_subcommand "$@" || return 1
  case $ilock_sub in
    add|remove|rm|set|unset|override)
      ilock_first_operand "config device $ilock_sub" 1 "" "--target" ${ilock_args[@]+"${ilock_args[@]}"} ;;
    get|show|list|ls) ;;
    *) ilock_undecided "config device $ilock_sub" ;;
  esac
}

# a profile is part of every instance that uses it, so changing one needs all of them; assigning one changes one instance
ilock_targets_profile() {
  ilock_subcommand "$@" || return 1
  case $ilock_sub in
    assign|apply|add|remove) ilock_first_operand "profile $ilock_sub" 1 "" "--target" ${ilock_args[@]+"${ilock_args[@]}"} ;;
    set|unset|edit) ilock_target_all=true ;;
    device)
      ilock_subcommand ${ilock_args[@]+"${ilock_args[@]}"} || return 1
      case $ilock_sub in
        add|remove|rm|set|unset|override) ilock_target_all=true ;;
        get|show|list|ls) ;;
        *) ilock_undecided "profile device $ilock_sub" ;;
      esac ;;
    show|get|list|ls|create|delete|copy|rename) ;;
    *) ilock_undecided "profile $ilock_sub" ;;
  esac
}

ilock_targets_storage() {
  ilock_subcommand "$@" || return 1
  case $ilock_sub in
    volume)
      ilock_subcommand ${ilock_args[@]+"${ilock_args[@]}"} || return 1
      case $ilock_sub in
        attach|detach)   # <pool> <volume> <instance>
          ilock_first_operand "storage volume $ilock_sub" 3 "" "--target --type" ${ilock_args[@]+"${ilock_args[@]}"} ;;
        attach-profile|detach-profile) ilock_target_all=true ;;
        create|delete|rm|list|ls|show|get|set|unset|edit|info|snapshot|copy|cp|move|mv|rename|restore|import|export) ;;
        *) ilock_undecided "storage volume $ilock_sub" ;;
      esac ;;
    create|delete|rm|list|ls|show|get|set|unset|edit|info|bucket) ;;
    *) ilock_undecided "storage $ilock_sub" ;;
  esac
}

ilock_targets_network() {
  ilock_subcommand "$@" || return 1
  case $ilock_sub in
    attach|detach) ilock_first_operand "network $ilock_sub" 2 "" "--target" ${ilock_args[@]+"${ilock_args[@]}"} ;;
    attach-profile|detach-profile) ilock_target_all=true ;;
    list|ls|show|info|get|create|delete|rm|set|unset|edit|rename|list-leases|list-allocations|acl|forward|peer|zone|load-balancer|integration|address-set) ;;
    *) ilock_undecided "network $ilock_sub" ;;
  esac
}

ilock_targets_admin() {
  ilock_subcommand "$@" || return 1
  case $ilock_sub in
    recover|shutdown) ilock_target_all=true ;;
    waitready) ;;
    *) ilock_undecided "admin $ilock_sub" ;;
  esac
}

ilock_targets_query() {
  local method=GET word path=""
  while [ $# -gt 0 ]; do
    word=$1; shift
    case $word in
      -X|--request) [ $# -gt 0 ] || { ilock_undecided query; return 1; }; method=$1; shift ;;
      --request=*) method=${word#*=} ;;
      -X?*) method=${word#-X}; method=${method#=} ;;
      -d|--data|--project) [ $# -gt 0 ] || { ilock_undecided query; return 1; }; shift ;;
      --data=*|--project=*|--raw|--wait|-q|--quiet|--verbose|--debug|--force-local) ;;
      -*) ilock_undecided query; return 1 ;;
      *) [ -z "$path" ] || { ilock_undecided query; return 1; }; path=$word ;;
    esac
  done
  case ${method^^} in
    GET) return 0 ;;
    POST|PUT|PATCH|DELETE) ilock_targets_request "${method^^}" "$path" ;;
    *) ilock_undecided "query -X" ;;
  esac
}

ilock_targets_request() {   # ilock_targets_request <changing method> <path of the API>
  local path=${2%%\?*} rest name below=""
  # what the server would rewrite is not what is read here
  if [[ $path == *..* || $path == *//* || $path == */./* || $path == *%* ]]; then ilock_undecided "query -X $1"; return 1; fi
  case $path in
    /1.0/instances|/1.0/containers|/1.0/virtual-machines)
      # a POST makes an instance whose name is in the data; a PUT changes the state of all
      [ "$1" = PUT ] || { ilock_undecided "query -X $1"; return 1; }
      ilock_target_all=true ;;
    /1.0/instances/*|/1.0/containers/*|/1.0/virtual-machines/*)
      rest=${path#/1.0/*/}
      name=${rest%%/*}
      [ "$name" = "$rest" ] || below=${rest#*/}
      if [ "$1" = POST ]; then
        case $below in
          exec|console) return 0 ;;
          ""|snapshots|rebuild) ;;   # POST on the instance renames or moves it: the new name is in the data, the old one is locked
          *) ilock_undecided "query -X $1"; return 1 ;;
        esac
      fi
      ilock_add_target "query -X $1" "$name" ;;
    /1.0/profiles|/1.0/profiles/*) ilock_target_all=true ;;
    *) ilock_undecided "query -X $1" ;;
  esac
}

# true when this command, run inside an instance, stops or reboots it
ilock_stops() {
  local program word
  while [ $# -gt 0 ]; do   # leave out what only runs the command that follows
    if [[ $1 =~ ^[A-Za-z_][A-Za-z0-9_]*= ]]; then shift; continue; fi
    case ${1##*/} in
      env|nohup|sudo|exec|setsid|command|if|then|else|while|do|!|-*) shift ;;
      timeout) shift; while [[ ${1:-} == -* ]]; do shift; done; [ $# -eq 0 ] || shift ;;
      *) break ;;
    esac
  done
  [ $# -gt 0 ] || return 1
  program=${1##*/}
  shift
  case $program in
    reboot|poweroff|halt|shutdown) return 0 ;;
    systemctl)
      for word in "$@"; do
        case $word in reboot|poweroff|halt|shutdown|kexec) return 0 ;; esac
      done ;;
    sh|bash)
      while [[ ${1:-} == -* ]]; do
        if [[ $1 =~ ^-[A-Za-z]*c$ ]]; then ilock_text_stops "${2:-}"; return; fi
        shift
      done ;;
  esac
  return 1
}

ilock_text_stops() {   # the text of `sh -c`: each command written in it
  local text=${1//[';&|(){}']/$'\n'} IFS=$' \t'
  local -a words
  while read -r -a words; do
    if ilock_stops ${words[@]+"${words[@]}"}; then return 0; fi
  done <<<"$text"
  return 1
}

# The lock covers what Hobnix changes from outside (owner decision of 2026-11-29): a command inside needs none, except a
# reboot or shutdown that is written out. A command that cannot be read is no reason to refuse.
ilock_targets_exec() {
  local instance="" word
  while [ $# -gt 0 ] && [ -z "$instance" ]; do
    word=$1; shift
    case $word in
      --env|--user|--group|--cwd|--mode|--project) [ $# -gt 0 ] || { ilock_undecided exec; return 1; }; shift ;;
      --*=*|-t|-T|-n|--force-interactive|--force-noninteractive|--disable-stdin|-q|--quiet|--verbose|--debug|--force-local) ;;
      -*) ilock_undecided exec; return 1 ;;
      *) instance=$word ;;
    esac
  done
  [ -n "$instance" ] || { ilock_undecided exec; return 1; }
  # the command follows `--`; without one, it follows the options after the instance
  local -a rest=("$@")
  while [ $# -gt 0 ] && [ "$1" != -- ]; do shift; done
  if [ $# -gt 0 ]; then
    shift
  else
    set -- ${rest[@]+"${rest[@]}"}
    while [[ ${1:-} == -* ]]; do
      case $1 in
        --env|--user|--group|--cwd|--mode) shift; [ $# -eq 0 ] || shift ;;
        *) shift ;;
      esac
    done
  fi
  if ilock_stops "$@"; then ilock_add_target exec "$instance"; fi
}

ilock_require() {
  local name
  ilock_targets "$@" || refuse_code instance.lock-missing "$ilock_why It was not run."
  ilock_load_held
  if $ilock_target_all && [ "$ilock_held_all" != x ]; then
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
      ilock_take shared "${ilock_names[@]}" || { ilock_busy; return; }
      if [ "$verb" = hold ]; then exec "${ilock_cmd[@]}"; fi
      ilock_run_and_release ;;
    *) fail "usage: ilock.sh ict <incus arguments> | run|hold [--wait S] <name>... -- <command>" ;;
  esac
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  set -uo pipefail
  ilock_main "$@"
fi

# shellcheck shell=bash
# Reads an `incus` command line and says which instances it changes, for the instance lock (#1339). It locks nothing,
# prints nothing and runs nothing. Sourced by ilock.sh; it needs no other file.
#
#   ilock_targets <incus arguments>   0: ilock_targets_found holds the names (none: the command changes no instance), and
#                                     ilock_target_all is true when it changes more than named instances.
#                                     1: it cannot be told; ilock_why says so.
#   ilock_changes_all                 after ilock_targets: whether ilock_target_all is true
#   ilock_targets_reason              after a 1: the sentence in ilock_why, for a command substitution
#   ilock_valid_name <name>           whether this is the name of an instance
#
# What counts as a change is the definition of scripts/dev/instance_lock_scan.py. A form that is not known here is
# refused: guessing "changes nothing" would run a change without its lock.

# the words that stop or reboot an instance from inside; the same list as STOP_WORD of the scanner
ilock_stop_words='reboot|poweroff|halt|shutdown|kexec'

# whether one of them stands in a text as a word of its own: also in quotes, behind a path or glued to punctuation, but
# not as the start of a longer name (reboot-notifier). The boundaries are the scanner's. The scanner looks a variable that a file does not
# assign up in all files, so the one that holds the words has a name of its own: as `pattern` it made unrelated code look like a stop.
ilock_has_stop_word() {
  local LC_ALL=C text ilock_stop_re="(^|[^A-Za-z0-9_])($ilock_stop_words)(\$|[^A-Za-z0-9_-])"
  for text in "$@"; do
    if [[ $text =~ $ilock_stop_re ]]; then return 0; fi
  done
  return 1
}

# also the guard of every lock path, which ilock.sh builds from a name
ilock_valid_name() { local LC_ALL=C; [[ $1 =~ ^[A-Za-z0-9][A-Za-z0-9-]{0,62}$ ]]; }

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

# what ilock_targets found, asked as calls
ilock_changes_all() { $ilock_target_all; }
ilock_targets_reason() { printf '%s' "$ilock_why"; }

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
    volume) ilock_targets_volume ${ilock_args[@]+"${ilock_args[@]}"} ;;
    create|delete|rm|list|ls|show|get|set|unset|edit|info|bucket) ;;
    *) ilock_undecided "storage $ilock_sub" ;;
  esac
}

ilock_targets_volume() {
  ilock_subcommand "$@" || return 1
  case $ilock_sub in
    attach|detach)   # <pool> <volume> <instance>
      ilock_first_operand "storage volume $ilock_sub" 3 "" "--target --type" ${ilock_args[@]+"${ilock_args[@]}"} &&
        ilock_add_volume "storage volume $ilock_sub" "${ilock_ops[1]}" ;;
    attach-profile|detach-profile) ilock_target_all=true ;;
    create|add|delete|rm|remove|rename|set|unset|edit|rebuild|restore)
      ilock_targets_own_volume "storage volume $ilock_sub" ${ilock_args[@]+"${ilock_args[@]}"} ;;
    snapshot)
      ilock_subcommand ${ilock_args[@]+"${ilock_args[@]}"} || return 1
      case $ilock_sub in
        create|add|delete|rm|remove|rename|restore)
          ilock_targets_own_volume "storage volume snapshot $ilock_sub" ${ilock_args[@]+"${ilock_args[@]}"} ;;
        list|ls|show) ;;
        *) ilock_undecided "storage volume snapshot $ilock_sub" ;;
      esac ;;
    copy|cp|move|mv) ilock_targets_volume_copy "storage volume $ilock_sub" ${ilock_args[@]+"${ilock_args[@]}"} ;;
    list|ls|show|get|info|export|import|import-url|file) ;;   # file: like `incus file`; import makes a custom volume
    *) ilock_undecided "storage volume $ilock_sub" ;;
  esac
}

# An instance's own disk is container/<name> or virtual-machine/<name>, maybe with /<snapshot> behind it; every other
# volume word is a custom volume (a share's), which is no instance (owner decision of 2026-11-29).
ilock_add_volume() {   # ilock_add_volume <verb> <volume word>
  local name
  [ -n "$2" ] || { ilock_undecided "$1"; return 1; }
  case $2 in
    container/*|virtual-machine/*) name=${2#*/}; ilock_add_target "$1" "${name%%/*}" ;;
  esac
}

ilock_targets_own_volume() {   # ilock_targets_own_volume <verb> <argument>...: <pool> <volume> [...]
  local verb=$1
  shift
  # no option picks the volume's type, the volume word alone does: --type (-t) is the content of a new volume
  ilock_operands 2 "-p --property --no-expiry --reuse" "--target --type -t --description --expiry" "$@" &&
    [ ${#ilock_ops[@]} -eq 2 ] || { ilock_undecided "$verb"; return 1; }
  ilock_add_volume "$verb" "${ilock_ops[1]}"
}

# <pool>/<volume>[/<snapshot>] <pool>/<volume>: the CLI copies and moves custom volumes only. p/container/a is to it the
# snapshot a of a volume named container, and to a reader the disk of the instance a: it cannot be told what was meant.
ilock_targets_volume_copy() {
  local verb=$1 word
  shift
  ilock_operands 0 "--volume-only --refresh --refresh-exclude-older" "--mode --target --destination-target --target-project" "$@" &&
    [ ${#ilock_ops[@]} -eq 2 ] || { ilock_undecided "$verb"; return 1; }
  for word in "${ilock_ops[@]}"; do
    case ${word#*/} in
      container/*|virtual-machine/*) ilock_undecided "$verb"; return 1 ;;
    esac
  done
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
  ilock_query_data=()
  while [ $# -gt 0 ]; do
    word=$1; shift
    case $word in
      -X|--request) [ $# -gt 0 ] || { ilock_undecided query; return 1; }; method=$1; shift ;;
      --request=*) method=${word#*=} ;;
      -X?*) method=${word#-X}; method=${method#=} ;;
      -d|--data) [ $# -gt 0 ] || { ilock_undecided query; return 1; }; ilock_query_data+=("$1"); shift ;;
      --data=*) ilock_query_data+=("${word#*=}") ;;
      --project) [ $# -gt 0 ] || { ilock_undecided query; return 1; }; shift ;;
      --project=*|--raw|--wait|-q|--quiet|--verbose|--debug|--force-local) ;;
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
          exec|console)   # the command run inside is in the data: the rule of `incus exec`
            ilock_has_stop_word ${ilock_query_data[@]+"${ilock_query_data[@]}"} || return 0 ;;
          ""|snapshots|rebuild) ;;   # POST on the instance renames or moves it: the new name is in the data, the old one is locked
          *) ilock_undecided "query -X $1"; return 1 ;;
        esac
      fi
      ilock_add_target "query -X $1" "$name" ;;
    /1.0/profiles|/1.0/profiles/*) ilock_target_all=true ;;
    *) ilock_undecided "query -X $1" ;;
  esac
}

# The lock covers what Hobnix changes from outside (owner decision of 2026-11-29): a command inside needs none, except a
# reboot or shutdown. Nothing of that command is followed (wrappers, shells, quoting have no end), so a stop word anywhere
# in its words is enough. A harmless command that holds one (`grep halt file`) needs the lock too. What cannot be seen is
# no reason to refuse: text sent on stdin, or put together inside the instance.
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
  if ilock_has_stop_word "$@"; then ilock_add_target exec "$instance"; fi
}

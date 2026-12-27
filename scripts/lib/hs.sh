#!/usr/bin/env bash
# The `hs` dispatcher: looks the words up in the command list (scripts/lib/registry.tsv plus the commands.tsv of every enabled
# extension package, scripts/lib/registry-load.sh) and runs the script.
# A row whose script is rust:<subcommand> runs the hobnix binary (docs/adr/0001-rust-strangler.md, row_command below).
# The Nix wrapper only opens the interface and escalates to root; everything else is here.
#   hs help [--all]              grouped list (--all adds the system commands)
#   hs help <words...>           what one command (or every command under those words) does, with the
#                                explanation from the script's header; works without the docs site
#   hs help --search <words>     full text search in the commands and the guides (docs/*.md), offline
#   hs sys registry              the registry as text
#   hs sys complete <words...>   candidates for the next word (shell completion)
#   hs sys <area> <verb>         system commands: machine-readable, for the interface and timers
# A person who runs a `hs sys ...` command by hand gets a short warning first; the interface,
# timers and tests set HS_CALLER (ui, timer, job, test, cli) and are not asked.
set -uo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
dir=$(dirname "$here")
. "$here/setting.sh"
. "$here/capability.sh"
. "$here/registry-load.sh"

rows() { registry_rows; }

# a script of the registry: a path under scripts/, or an absolute one (a file of an extension package, written as @/file there)
script_file() { case "$1" in /*) printf '%s' "$1" ;; *) printf '%s' "$dir/$1" ;; esac; }

# A row whose script is rust:<subcommand> (docs/adr/0001-rust-strangler.md) runs `hobnix <subcommand>` with the same arguments.
# The binary: HOBNIX_BIN (a dev build, tests), else hobnix on PATH. Without it the row's flag fallback:<script> runs the old script
# (the side-by-side release); a row without that flag fails with exit 2.
run_cmd=()
row_command() {   # row_command <script> <flags>: sets run_cmd (the program and its first words)
  local sub bin fb
  case "$1" in
    rust:*) ;;
    *)
      # a row of a package that speaks the command protocol (flag proto, registry-load.sh): ext_proto.py runs the program and renders its answer
      case ",${2:-}," in
        *,proto,*)
          local pk=${row_path#sys }; pk=${pk#ext }; pk=${pk%% *}
          run_cmd=(python3 -I "$here/ext_proto.py" dispatch --kind "$row_kind" --package "$pk" --path "$row_path" --flags "${2:-}" -- "$(script_file "$1")")
          return 0 ;;
      esac
      run_cmd=(bash "$(script_file "$1")"); return 0 ;;
  esac
  sub=${1#rust:}
  bin=${HOBNIX_BIN:-}
  if [ -n "$bin" ]; then
    [ -x "$bin" ] || { . "$here/ui.sh"; warn "$(t 'hobnix: HOBNIX_BIN is not a program: %s' "$bin")" >&2; exit 2; }
  else
    bin=$(command -v hobnix 2>/dev/null || true)
  fi
  if [ -n "$bin" ]; then run_cmd=("$bin" "$sub"); return 0; fi
  case ",${2:-}," in
    *,fallback:*) fb=${2#*fallback:}; fb=${fb%%,*}; run_cmd=(bash "$(script_file "$fb")"); return 0 ;;
  esac
  . "$here/ui.sh"; warn "$(t 'hobnix: the Rust program for hs sys %s is missing (HOBNIX_BIN, or hobnix on the PATH)' "$sub")" >&2
  exit 2
}

# header text of a script: "# help:" / "# help.<lang>:" and "# args:"
# the script that documents a row: the row's own, or for a rust: row its fallback:<script> (the comment block lives there)
doc_script() {   # doc_script <script> <flags>
  case "$1" in
    rust:*) case ",${2:-}," in *,fallback:*) local fb=${2#*fallback:}; printf '%s' "${fb%%,*}"; return 0 ;; esac ;;
  esac
  printf '%s' "$1"
}
header() {   # header <script> <key>
  case "$1" in rust:*) return 0 ;; esac
  sed -n "s/^# $2: //p" "$(script_file "$1")" | head -n1
}
help_of() {   # help_of <script> <help_en>: the English description (the row, else the script header)
  local d=$2
  [ "$d" != "-" ] || d=$(header "$1" help)
  printf '%s' "$d"
}

tr_txt() {   # the few sentences of the dispatcher itself
  case "$1" in
    usage) echo "usage: hs <command> [args]" ;;
    cmds) echo "commands:" ;;
    sys) echo "system commands (for the interface and timers):" ;;
    list) echo "show this list" ;;
    unknown) echo "hs: unknown command" ;;
    warn) echo "This is a system command: it is meant for the interface and timers, not for the hand." ;;
    ask) echo "Run it anyway?" ;;
    long) echo "This can take long (minutes to hours) and puts load on the disks." ;;
    bg) echo "Run it in the background as a job? (No = wait here)" ;;
    nocmd) echo "No such command" ;;
    s_cmds) echo "commands:" ;;
    s_docs) echo "guides:" ;;
    s_more) echo "... more matches, search more precisely" ;;
    s_none) echo "Nothing found for" ;;
    s_usage) echo "usage: hs help --search <word>" ;;
  esac
}

# A command of a capability that is off (flag capability:<name>, docs/PLAN-modular-core.md step 3) is left out of `hs help`;
# `hs help --all` and `hs help <command>` still show it, and it can be run: `hs vps key` is how the vps capability is set up.
cap_hidden() {   # cap_hidden <flags>: true for a row of a capability that is off
  local c
  case ",${1:-}," in *,capability:*) ;; *) return 1 ;; esac
  c=${1#*capability:}; c=${c%%,*}
  ! capability_on "$c"
}

usage() {   # usage [--all]
  [ -n "${ui:-}" ] || . "$here/ui.sh"
  local kind path script args hen a
  help_usage "$(tr_txt usage)"; help_section "$(tr_txt cmds)"
  while IFS=$'\t' read -r kind path script args hen _ flags; do
    [ "$kind" = user ] || continue
    case ",${flags:-}," in *,nohelp,*) continue ;; esac
    [ "${1:-}" = --all ] || ! cap_hidden "${flags:-}" || continue
    # a blank line between the groups (disk, share, ct, ...)
    [ "${path%% *}" = "${prev:-}" ] || { [ -z "${prev:-}" ] || echo; prev=${path%% *}; }
    a=""
    [ "$hen" != "-" ] || a=$(header "$(doc_script "$script" "${flags:-}")" args)
    help_item "$path" "$(help_of "$script" "$hen")" "$a"
  done < <(rows)
  help_item "help [--all]" "$(tr_txt list)"
  if [ "${1:-}" = --all ]; then
    help_section "$(tr_txt sys)"
    while IFS=$'\t' read -r kind path script args hen _; do
      [ "$kind" = sys ] || continue
      help_item "$path" "$(help_of "$script" "$hen")"
    done < <(rows)
  fi
}

# What one command does: every user row whose path starts with the words (a <value> in the path
# matches any word), with the text from the script's header comment below its "# args:" line.
help_for() {   # help_for <words...>
  [ -n "${ui:-}" ] || . "$here/ui.sh"
  local kind path script args hen flags words i ok w a n=0 t took detail pass
  local -a typed=("$@")
  # pass 1: the words are all command words (hs help share rename); pass 2: a word may be a value (hs help share docs)
  for pass in 1 2; do
    while IFS=$'\t' read -r kind path script args hen _ flags; do
      [ "$kind" = user ] || continue
      read -ra words <<<"$path"
      ok=1; t=0; took=0
      for ((i = 0; i < ${#words[@]} && t < ${#typed[@]}; i++)); do
        w=${words[$i]}
        case "$w" in
          "<"*)
            if [ -n "${words[$((i + 1))]:-}" ] && [ "${words[$((i + 1))]}" = "${typed[$t]}" ]; then :
            elif [ "$pass" = 2 ]; then t=$((t + 1)); took=1
            else ok=0; break; fi ;;
          *) if [ "$w" = "${typed[$t]}" ]; then t=$((t + 1)); else ok=0; break; fi ;;
        esac
      done
      [ "$ok" = 1 ] && [ "$t" -ge "${#typed[@]}" ] || continue
      [ "$pass" = 1 ] || [ "$took" = 1 ] || continue
      case ",${flags:-}," in *,nohelp,*) continue ;; esac
      n=$((n + 1))
      a=""
      [ "$hen" != "-" ] || a=$(header "$(doc_script "$script" "${flags:-}")" args)
      [ "$a" != "(none)" ] || a=""
      help_cmd "hs $path" "$a" "$(help_of "$script" "$hen")"
      # the comment block under "# args:" explains how it works
      detail=$(awk '/^# args:/ { on = 1; next } on && /^# / { sub(/^# /, ""); print "    " $0; n++; if (n >= 14) exit } on && !/^#/ { exit }' "$(script_file "$(doc_script "$script" "${flags:-}")")" 2>/dev/null || true)
      [ -z "$detail" ] || help_note "$detail"
      echo
    done < <(rows)
    [ "$n" = 0 ] || return 0
  done
  warn "$(tr_txt nocmd): hs ${typed[*]}" >&2
  next_step "hs help" >&2
  return 1
}

# hs help --search <words>: offline full text search in the commands (path and help text in the
# language in use) and in the guides (docs/*.md). Plain text, case-insensitive, changes nothing.
search() {   # search <words...>
  local q=$* kind path script args hen flags h n=0 d=0 docs f line no txt hay max=30
  local lq=${q,,}
  [ -n "${ui:-}" ] || . "$here/ui.sh"
  docs=$(dirname "$dir")/docs
  while IFS=$'\t' read -r kind path script args hen _ flags; do
    [ "$kind" = user ] || continue
    case ",${flags:-}," in *,nohelp,*) continue ;; esac
    h=$(help_of "$script" "$hen")
    hay="hs ${path,,}${h,,}"
    case "$hay" in *"$lq"*) ;; *) continue ;; esac
    [ "$n" -gt 0 ] || help_section "$(tr_txt s_cmds)"
    n=$((n + 1))
    help_item "hs $path" "$h"
  done < <(rows)
  if [ -d "$docs" ]; then
    while IFS= read -r line; do
      if [ "$d" -eq 0 ]; then help_section "$(tr_txt s_docs)"; fi
      d=$((d + 1))
      [ "$d" -le "$max" ] || continue
      f=${line%%:*}; line=${line#*:}
      no=${line%%:*}; txt=${line#*:}
      txt=$(printf '%s' "$txt" | sed -E 's/^[[:space:]#>*|-]+//; s/[[:space:]]+/ /g')
      [ "${#txt}" -le 110 ] || txt="${txt:0:107}..."
      line "docs/$(basename "$f"):$no: $txt"
    done < <(grep -n -i -e "$(printf '%s' "$q" | sed 's/[][\.*^$/]/\\&/g')" "$docs"/*.md 2>/dev/null || true)
    [ "$d" -le "$max" ] || line "$(tr_txt s_more)"
  fi
  if [ "$n" -eq 0 ] && [ "$d" -eq 0 ]; then
    warn "$(tr_txt s_none): $q"
    return 1
  fi
  return 0
}

# --- completion ---------------------------------------------------------------------
cache_dir=${HS_COMPLETE_DIR:-/run/hs/complete}
cached() {   # cached <name> <command...>: output of an unprivileged lookup, kept 30 s
  local f=$cache_dir/$1 age
  shift
  if [ -f "$f" ]; then
    age=$(( $(date +%s) - $(stat -c %Y "$f") ))
    if [ "$age" -lt 30 ]; then cat "$f"; return; fi
  fi
  mkdir -p "$cache_dir" 2>/dev/null || { "$@" 2>/dev/null; return; }
  "$@" 2>/dev/null | tee "$f.tmp.$$" >/dev/null
  mv -f "$f.tmp.$$" "$f" 2>/dev/null; cat "$f" 2>/dev/null
}
values_of() {   # values_of <placeholder>
  case "$1" in
    "<share>") cached shares sh -c 'ls "${HS_BULK:-/bulk}/shares" "${HS_BULK:-/bulk}/sensitive" 2>/dev/null | grep -v "^$\|:$"' | sort -u ;;
    "<pool>")  cached pools sh -c '{ zpool list -H -o name 2>/dev/null; printf "bulk\nfast\n"; } | sort -u' ;;
    "<ct>")    cached cts sh -c 'incus list -f csv -c n 2>/dev/null' ;;
    "<user>")  if capability_on ad; then cached users sh -c 'wbinfo -u 2>/dev/null | sed "s/^.*\\\\//"'
               else cached users sh -c 'pdbedit -L 2>/dev/null | cut -d: -f1'; fi ;;
    "<group>") if capability_on ad; then cached groups sh -c 'wbinfo -g 2>/dev/null | sed "s/^.*\\\\//"'
               else cached groups sh -c 'getent group 2>/dev/null | awk -F: "\$3 >= 2000 && \$3 <= 2999 { print \$1 }"'; fi ;;
    "<disk>")  cached disks sh -c 'ls /dev/disk/by-id 2>/dev/null | grep -v -- "-part[0-9]*$\|^wwn-"' ;;
    "<package>") ext_package_names ;;
  esac
}
complete_words() {   # complete_words <typed words...>: what can come next
  local typed=("$@") n=$# kind path script i ok w words lit
  local -a seen=() seen_ph=()
  while IFS=$'\t' read -r kind path script _; do
    read -ra words <<<"$path"
    [ "${#words[@]}" -gt "$n" ] || continue
    ok=1; lit=1
    for ((i = 0; i < n; i++)); do
      w=${words[$i]}
      case "$w" in "<"*) lit=0 ;; *) [ "$w" = "${typed[$i]}" ] || { ok=0; break; } ;; esac
    done
    [ "$ok" = 1 ] || continue
    # system commands only show once `sys` was typed
    if [ "$kind" = sys ] && [ "${typed[0]:-}" != sys ]; then continue; fi
    # a word typed as a value (a disk, a share) must not hide what the literal paths offer
    if [ "$lit" = 1 ]; then seen+=("${words[$n]}"); else seen_ph+=("${words[$n]}"); fi
  done < <(rows)
  [ ${#seen[@]} -gt 0 ] || [ ${#seen_ph[@]} -eq 0 ] || seen=("${seen_ph[@]}")
  # but values and literals can both follow: `hs share <TAB>` = add, repair and the shares
  [ "$n" -ne 1 ] || [ ${#seen_ph[@]} -eq 0 ] || seen+=("${seen_ph[@]}")
  [ "$n" -gt 0 ] || seen+=(help sys)
  local c
  [ ${#seen[@]} -gt 0 ] || return 0
  for c in $(printf '%s\n' "${seen[@]}" | sort -u); do
    case "$c" in "<"*) values_of "$c" ;; *) echo "$c" ;; esac
  done
}

# --- lookup -------------------------------------------------------------------------
# Longest registry path that matches the start of the arguments; <values> match any word and
# are passed on to the script in order.
find_row() {   # find_row <args...> -> sets row_* and consumed
  local best=0 kind path script args hen flags words i ok w
  local -a all=("$@") vals=()
  row_script=""; row_vals=()
  while IFS=$'\t' read -r kind path script args hen _ flags; do
    read -ra words <<<"$path"
    [ "${#words[@]}" -le "$#" ] || continue
    [ "${#words[@]}" -gt "$best" ] || continue
    ok=1; vals=()
    for ((i = 0; i < ${#words[@]}; i++)); do
      w=${words[$i]}
      case "$w" in
        "<"*) vals+=("${all[$i]}") ;;
        *) [ "$w" = "${all[$i]}" ] || { ok=0; break; } ;;
      esac
    done
    [ "$ok" = 1 ] || continue
    best=${#words[@]}; row_kind=$kind; row_path=$path; row_script=$script; row_args=$args; row_flags=${flags:-}
    row_vals=("${vals[@]+"${vals[@]}"}")
  done < <(rows)
  consumed=$best
}

# The arguments for the script: the values first, then the fixed arguments, then what the person
# typed after the words. A fixed-arguments field with {1} {2} ... {rest} is a template instead:
# `--test {rest} {1}` for `hs disk sda test short` -> `--test short sda`. Without {rest} it takes only the options it names:
# {?--dry-run} passes --dry-run on when it was typed, {?--repo=} passes --repo and the word after it (extra_guard refuses the rest).
build_args() {
  cmd_args=()
  local fixed=() t
  [ "$row_args" = "-" ] || read -ra fixed <<<"$row_args"
  case "$row_args" in
    *"{"*)
      for t in ${fixed[@]+"${fixed[@]}"}; do
        case "$t" in
          "{rest}") cmd_args+=(${rest[@]+"${rest[@]}"}) ;;
          "{?"*"}")   # an option the row names, only when typed
            local o=${t#\{?} i3
            o=${o%\}}
            for ((i3 = 0; i3 < ${#rest[@]}; i3++)); do
              [ "${rest[$i3]}" = "${o%=}" ] || continue
              cmd_args+=("${o%=}")
              case "$o" in *=) cmd_args+=("${rest[$((i3 + 1))]:-}") ;; esac
              break
            done ;;
          "{"[1-9]"}") t=${t#\{}; t=${t%\}}; cmd_args+=("${row_vals[$((t - 1))]}") ;;
          *"{"*"}"*)   # a token with a value inside: ip={rest} -> ip=10.10.95.5
            local i2
            for i2 in 1 2 3 4 5 6 7 8 9; do t=${t//\{$i2\}/${row_vals[$((i2 - 1))]:-}}; done
            t=${t//\{rest\}/${rest[*]:-}}
            cmd_args+=("$t") ;;
          *) cmd_args+=("$t") ;;
        esac
      done ;;
    *) cmd_args=(${row_vals[@]+"${row_vals[@]}"} ${fixed[@]+"${fixed[@]}"} ${rest[@]+"${rest[@]}"}) ;;
  esac
}

# A template without {rest} has no place for what is typed after the row's words, except the options it names ({?--x}, {?--x=}): the
# rest is refused, never dropped (#1345: `stop --dry-run` really stopped the instance). --foreground on a long row is honoured: it runs here.
extra_guard() {   # extra_guard <typed after the words...>
  case "$row_args" in *"{rest}"*) return 0 ;; *"{"*) ;; *) return 0 ;; esac
  local x taken=" "   # an option with a value counts once: build_args passes the first, a second would be dropped
  while [ $# -gt 0 ]; do
    x=$1; shift
    case ",$row_flags,=$x" in *,long,*"=--foreground") continue ;; esac
    if [[ $x == --* && $x != *[[:space:]]* && $x != *[{}=]* ]]; then
      case " $row_args " in
        *" {?$x} "*) continue ;;
        *" {?$x=} "*) if [ $# -gt 0 ] && [[ $taken != *" $x "* ]]; then taken+="$x "; shift; continue; fi ;;
      esac
    fi
    . "$here/ui.sh"
    warn "$(t "'hs %s' does not take '%s'. Nothing was run." "${typed[*]}" "$x")" >&2
    next_step "hs help ${typed[*]}" >&2
    exit 1
  done
}

# A long command says so first and, when confirmed on a terminal, runs as a job
long_guard() {   # long_guard <args...>
  case ",$row_flags," in *,long,*) ;; *) return 0 ;; esac
  [ -z "${HS_CALLER:-}" ] || return 0
  { [ -t 1 ] || [ -n "${HS_FORCE_TTY:-}" ]; } || return 0
  local a=() x fg=0
  for x in "$@"; do   # a plan or a help text is not the long work: no offer
    case "$x" in --dry-run|-h|--help) return 0 ;; esac
    # a --hs-words row takes only --foreground besides --dry-run: the script refuses anything else at once, not inside a job
    case "$row_args" in *--hs-words*) [ "$x" = --foreground ] || return 0 ;; esac
  done
  for x in "$@"; do if [ "$x" = --foreground ]; then fg=1; else a+=("$x"); fi; done
  set -- ${a[@]+"${a[@]}"}
  [ "$fg" = 0 ] || { rest=("$@"); return 0; }
  . "$here/ui.sh"; . "$here/job.sh"
  warn "$(tr_txt long)"
  if confirm "$(tr_txt bg)"; then
    local unit
    rest=("$@"); build_args
    local shown=$row_path v   # the command as typed: the values instead of <pool>, <share>, ...
    for v in ${row_vals[@]+"${row_vals[@]}"}; do
      [[ $shown =~ ^([^<]*)\<[^\>]*\>(.*)$ ]] && shown="${BASH_REMATCH[1]}$v${BASH_REMATCH[2]}"
    done
    # A change of one instance (hs ct <ct> update): the request is refused when that instance is being changed now (ADR 0038 N3).
    # Nothing is kept: the job takes the lock itself.
    if [ "$row_script" = manage-ct.sh ]; then
      . "$here/ilock.sh"
      refuse_terminal() { fail "$1"; }   # refuse_code: a person is at the terminal here
      ilock --wait 0 "${row_vals[0]}" -- true
      unset -f refuse_terminal
    fi
    # repair actions (ADR 0038 JR20) start also when the job list cannot be saved
    local repair=; case "$row_path" in update|rebuild|"system gc"|"disk <disk> recover") repair=1 ;; esac
    unit=$(HS_JOB_REPAIR=$repair hs_job "${shown// /-}" "hs $shown" -- "${run_cmd[@]}" ${cmd_args[@]+"${cmd_args[@]}"}) || exit 1
    ok "$(t 'Started as job %s. Follow it: hs job follow %s' "$unit" "$unit")"
    exit 0
  fi
  rest=("$@")
}

sys_guard() {
  [ "$row_kind" = sys ] || return 0
  [ -z "${HS_CALLER:-}" ] || return 0
  { [ -t 1 ] || [ -n "${HS_FORCE_TTY:-}" ]; } || return 0
  . "$here/ui.sh"
  warn "$(tr_txt warn)"
  confirm "$(tr_txt ask)" || exit 1
}

cmd=${1:-help}
case "$cmd" in
  help|-h|--help)
    case "${2:-}" in
      ""|--all) usage "${2:-}"; exit 0 ;;
      --search) [ $# -ge 3 ] || { . "$here/ui.sh"; say "$(tr_txt s_usage)" >&2; exit 1; }
                search "${@:3}"; exit $? ;;
      *) help_for "${@:2}"; exit $? ;;
    esac ;;
esac

# An extension package that is off: say how to switch it on instead of "unknown command"
ext_off_guard() {   # ext_off_guard <args...>
  [ "${1:-}" = ext ] && [ -n "${2:-}" ] || return 0
  ext_package_dir "$2" >/dev/null || return 0
  ext_package_on "$2" && return 0
  . "$here/ui.sh"
  warn "$(t "The extension '%s' is off." "$2")" >&2
  next_step "hs ext enable $2" >&2
  exit 1
}

# A row with the flag legacy:<new words> is an old command word that moved into an extension: it says so (stderr) and still runs for one
# release when the extension is on; when it is off it only says how to switch it on.
legacy_guard() {
  local new name
  case ",$row_flags," in *,legacy:*) ;; *) return 0 ;; esac
  new=${row_flags#*legacy:}; new=${new%%,*}
  name=${new#ext }; name=${name%% *}
  . "$here/ui.sh"
  warn "$(t "'hs %s' has moved to the extension %s: hs %s" "$row_path" "$name" "$new")" >&2
  if ! ext_package_on "$name"; then
    next_step "hs ext enable $name" >&2
    exit 1
  fi
  # the old words run the script of the new row (a package script, as an absolute path); the script column of a legacy row is only a placeholder
  local s
  s=$(rows | awk -F'	' -v p="$new" '$2 == p { print $3; exit }')
  [ -n "$s" ] || { warn "$(t "The extension '%s' has no command 'hs %s'." "$name" "$new")" >&2; exit 1; }
  row_script=$s
}

if [ "$cmd" = sys ] && [ "${2:-}" = registry ]; then
  printf '%s\n' "kind	path	script	args"
  while IFS=$'\t' read -r kind path script args _; do printf '%s\t%s\t%s\t%s\n' "$kind" "$path" "$script" "$args"; done < <(rows)
  exit 0
fi
if [ "$cmd" = sys ] && [ "${2:-}" = complete ]; then
  shift 2
  complete_words "$@"
  exit 0
fi

find_row "$@"
if [ -z "$row_script" ] || [ "$row_script" = "-" ]; then
  ext_off_guard "$@"
  . "$here/ui.sh"
  # a bare group word (hs fm, hs share): its commands are the help, not "unknown command"
  if [ $# -eq 1 ] && [ "$1" != sys ] && help_for "$1" >/dev/null 2>&1; then help_for "$1"; exit 0; fi
  warn "$(tr_txt unknown) '$*'" >&2
  usage >&2
  exit 1
fi
typed_words="${*:1:$consumed}"
shift "$consumed"
legacy_guard
row_command "$row_script" "$row_flags"
# before long_guard: a background job runs the same wrapped command
# the secrets of a package (ADR 0057): when the command is a file of a package, CREDENTIALS_DIRECTORY is that package's alone or unset.
# A protocol row gets it from ext_proto.py, which also puts the states into the request; every other program is wrapped here.
secret_owner "$(script_file "$row_script")"
if [ -n "$SECRET_OWNER" ] && [ "${row_script#rust:}" = "$row_script" ]; then
  unset CREDENTIALS_DIRECTORY
  case ",$row_flags," in
    *,proto,*) ;;
    *) ! secret_declared "$SECRET_OWNER" || run_cmd=(bash "$here/pkg-secret.sh" run "${SECRET_OWNER##*/}" -- "${run_cmd[@]}") ;;
  esac
fi
extra_guard "$@"
sys_guard
# system commands (hs sys ...) are for programs and timers: never the styled form, even on a terminal
[ "$row_kind" != sys ] || export HS_PLAIN=1
rest=("$@")
long_guard "$@"
build_args
# package scripts find the core helpers through HS_SCRIPTS (the scripts folder this dispatcher belongs to)
export HS_SCRIPTS="$dir"
case ",$row_flags," in
  *,changes,*)
    # a change: after the command, any exit code, the live state of its area is read again (topic: flag, default system); the exit code stays the script's
    . "$here/live.sh"
    # every topic: word of the row is a change area that is read again (a package install also changes the instances: topic:system,topic:instances)
    local_grps=()
    for w in ${row_flags//,/ }; do case "$w" in topic:*) local_grps+=("event:area.${w#topic:}") ;; esac; done
    [ "${#local_grps[@]}" -gt 0 ] || local_grps=(event:area.system)
    if "${run_cmd[@]}" ${cmd_args[@]+"${cmd_args[@]}"}; then rc=0; else rc=$?; fi
    # also after a failure: a half-done change leaves a changed state (docs/adr/0005-events.md, rule 8)
    live_refresh "${local_grps[@]}"
    # who did what: the words typed and the exit code, never the arguments after them (scripts/lib/audit.sh)
    . "$here/audit.sh"; audit_record "$typed_words" "$rc" "$row_flags"
    case "$row_path" in "ext "*) w=${row_path#ext }; live_refresh "@ext-${w%% *}" ;; esac   # a package's own topics
    exit "$rc" ;;
esac
exec "${run_cmd[@]}" ${cmd_args[@]+"${cmd_args[@]}"}

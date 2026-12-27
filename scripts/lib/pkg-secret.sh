#!/usr/bin/env bash
# The secrets of packages (ADR 0057, hobnix/core#1125). A package declares [[secret]] in package.toml; a person sets the value; the core
# keeps it in <state>/pkg-secrets/<package>/<name> (root only; with a vault the path is a link into it) and hands it to the package as
# the file secret-<name> in $CREDENTIALS_DIRECTORY. The value goes through files and stdin only: never argv, never the environment,
# never a shell variable, never output.
#
# Run, not sourced: bash pkg-secret.sh <verb> ...
#   set <package> <name>        a person sets a value: hidden prompt on a terminal, else stdin
#   list [<package>]            every declared or kept secret with its state ok|missing|locked
#   remove <package> <name> [--yes | --confirm-name <name>]
#   names <package>             the names that are kept, one per line (the plan of hs pkg remove)
#   locked <package>            the kept names the closed vault holds, one per line
#   drop <package>              remove every secret of a package (hs pkg remove); the vault is open
#   declared <package>          name TAB kind of every declared secret
#   check <package> <name>      kind TAB ok|missing|locked TAB none|open|closed (the vault); nothing for a name the package does not declare
#   grant <package>             for systemd LoadCredential=: name TAB state TAB file (- unless ok); logs the hand-over
#   open <package>              a private folder with the files: `dir TAB <path>`, then name TAB state; the caller removes the folder
#   run <package> -- <cmd...>   run a command with CREDENTIALS_DIRECTORY set to such a folder, removed when it ends
# Test knobs: HS_STATE_DIR, HS_VAULT_DIR, HS_VAULT_OPEN, HS_PKG_CRED_DIR (default /run/hs-pkg-cred), HS_PKG_SECRET_LOG (a file instead of the journal).
set -euo pipefail
lib=$(cd "${BASH_SOURCE[0]%/*}" && pwd)
. "$lib/ui.sh"
. "$lib/secret.sh"
st=${HS_STATE_DIR:-/var/lib/hs}
store=$st/pkg-secrets
cred_root=${HS_PKG_CRED_DIR:-/run/hs-pkg-cred}
max_bytes=65536
unfinished=()   # files of a set that did not finish, removed at exit
folder=""       # the folder of a run, removed at exit

valid_package() { [[ "${1:-}" =~ ^[a-z][a-z0-9-]{0,40}$ ]]; }
valid_name() { [[ "${1:-}" =~ ^[a-z][a-z0-9_-]{0,40}$ ]]; }
need_words() {   # need_words <package> [<name>]
  valid_package "${1:-}" || fail "$(t "'%s' is not a package name." "${1:-}")"
  [ $# -lt 2 ] || valid_name "$2" || fail "$(t "'%s' is not a secret name." "$2")"
}

# the journal entry of ADR 0057 S6: what happened to which secret, never the value or its length
record() {   # record <set|removed|handed-over> <package> <name>
  local text="secret $1: $2/$3"
  if [ -n "${HS_PKG_SECRET_LOG:-}" ]; then printf '%s\n' "$text" >> "$HS_PKG_SECRET_LOG"
  else logger -t hs-pkg-secret -- "$text" 2>/dev/null || true; fi
}

declared() {   # name TAB kind
  python3 -I "$lib/../pkg.py" secrets "$1" 2>/dev/null || true
}
kind_of() { declared "$1" | awk -F'\t' -v n="$2" '$1 == n { print $2 }'; }
names() {   # the kept names, also the ones the closed vault holds (dangling links)
  local f
  for f in "$store/$1"/*; do
    [ -e "$f" ] || [ -L "$f" ] || continue
    f=${f##*/}
    valid_name "$f" && printf '%s\n' "$f"
  done
  return 0
}
state_of() { secret_state "$store/$1/$2"; }
locked_names() {
  local n
  while IFS= read -r n; do
    [ "$(state_of "$1" "$n")" != locked ] || printf '%s\n' "$n"
  done < <(names "$1")
  return 0
}

# the value on stdin into the file $1 (mode 0600), checked for its kind
read_value() {   # read_value <file> <line|text>
  local file=$1 kind=$2 size newlines
  head -c $((max_bytes + 1)) > "$file"
  size=$(wc -c < "$file")
  [ "$size" -le "$max_bytes" ] || { warn "$(t 'A secret is at most 64 KiB.')" >&2; return 1; }
  [ "$(tr -cd '\000' < "$file" | wc -c)" -eq 0 ] || { warn "$(t 'A secret is text: it has no zero byte.')" >&2; return 1; }
  if [ "$kind" = line ]; then
    newlines=$(tr -cd '\n' < "$file" | wc -c)
    # one final newline is the end of the line, not part of the value
    if [ "$newlines" -eq 1 ] && [ "$(tail -c 1 "$file" | wc -l)" -eq 1 ]; then truncate -s -1 "$file"
    elif [ "$newlines" -ne 0 ]; then warn "$(t 'This secret is one line: the input has more than one.')" >&2; return 1; fi
  fi
  [ -s "$file" ] || { warn "$(t 'Nothing was entered.')" >&2; return 1; }
}

# from the terminal without an echo: one line, or for kind text everything up to Ctrl-D
prompt_value() {   # prompt_value <kind>
  local saved
  saved=$(stty -g)
  trap 'stty "$saved" 2>/dev/null || true' EXIT
  trap 'exit 130' INT TERM
  stty -echo
  if [ "$1" = line ]; then
    printf '%s ' "$(t 'Value (not shown):')" >&2
    head -n 1
  else
    printf '%s\n' "$(t 'Paste the value (not shown), then press Ctrl-D on an empty line:')" >&2
    cat
  fi
  stty "$saved"
  echo >&2
}

cmd_set() {
  [ $# -eq 2 ] || fail "$(t 'Usage: hs pkg secret set <package> <name>')"
  local package=$1 name=$2 path kind target tmp
  need_words "$package" "$name"
  kind=$(kind_of "$package" "$name")
  [ -n "$kind" ] || fail "$(t "The package %s declares no secret '%s'." "$package" "$name")"
  path=$store/$package/$name
  if vault_configured && ! vault_is_open; then vault_locked_note >&2; exit 1; fi
  umask 077
  mkdir -p "$store/$package"
  chmod 700 "$store" "$store/$package"
  if vault_configured; then
    target=${HS_VAULT_DIR:-/var/lib/hs-vault}/secrets/pkg-secrets/$package/$name
    mkdir -p "${target%/*}"
    chmod 700 "${target%/*/*}" "${target%/*}"
  else
    target=$path
  fi
  # written beside its final place first: a refused or broken input leaves the old value as it was
  tmp=$(mktemp "${target%/*}/.new.XXXXXX")
  unfinished=("$tmp")
  trap 'rm -f -- "${unfinished[@]}"' EXIT
  if [ -t 0 ]; then
    local typed
    typed=$(mktemp "${target%/*}/.typed.XXXXXX")
    unfinished+=("$typed")
    ( prompt_value "$kind" > "$typed" ) || exit 1
    read_value "$tmp" "$kind" < "$typed" || exit 1
    rm -f -- "$typed"
  else
    read_value "$tmp" "$kind" || exit 1
  fi
  if vault_configured; then
    # a value from before the vault was set up is a plain file: overwrite it, then the path becomes the link
    if [ -f "$path" ] && [ ! -L "$path" ]; then shred -n 1 -u -- "$path" 2>/dev/null || rm -f -- "$path"; fi
    secret_prepare "pkg-secrets/$package/$name" "$st" || exit 1
  fi
  mv -f -- "$tmp" "$target"
  trap - EXIT
  record set "$package" "$name"
  ok "$(t 'Secret %s of %s is set.' "$name" "$package")"
  vault_configured || note "$(t 'There is no vault: the value is a root-only file on the system disk, not encrypted.')"
}

cmd_list() {
  local package name kind rows="" packages=()
  if [ $# -gt 0 ]; then need_words "$1"; packages=("$1")
  else
    local d
    for d in "$st"/packages/current/*/ "$store"/*/; do
      [ -d "$d" ] || continue
      d=${d%/}; d=${d##*/}
      valid_package "$d" && [[ " ${packages[*]-} " != *" $d "* ]] && packages+=("$d")
    done
  fi
  for package in ${packages[@]+"${packages[@]}"}; do
    local -A seen=()
    while IFS=$'\t' read -r name kind; do
      [ -n "$name" ] || continue
      seen[$name]=1
      rows+="$package"$'\t'"$name"$'\t'"$kind"$'\t'"$(state_of "$package" "$name")"$'\n'
    done < <(declared "$package")
    # kept but no longer declared: shown, so that a person can remove it
    while IFS= read -r name; do
      [ -n "${seen[$name]:-}" ] || rows+="$package"$'\t'"$name"$'\t'"-"$'\t'"$(state_of "$package" "$name")"$'\n'
    done < <(names "$package")
    unset seen
  done
  if [ -z "$rows" ]; then note "$(t 'No package declares a secret.')"; return 0; fi
  { thead 'Package' 'Secret' 'Kind' 'State'; printf '%s' "$rows"; } | table
}

cmd_remove() {
  [ $# -ge 2 ] || fail "$(t 'Usage: hs pkg secret remove <package> <name>')"
  local package=$1 name=$2 yes=0 confirmed="" path
  shift 2
  need_words "$package" "$name"
  while [ $# -gt 0 ]; do
    case "$1" in
      --yes) yes=1; shift ;;
      --confirm-name) confirmed=${2:-}; shift 2 ;;
      *) fail "$(t 'Unknown option %s' "$1")" ;;
    esac
  done
  path=$store/$package/$name
  [ -e "$path" ] || [ -L "$path" ] || fail "$(t 'Secret %s of %s is not set.' "$name" "$package")"
  [ "$(state_of "$package" "$name")" != locked ] || { vault_locked_note >&2; exit 1; }
  step "$(t 'Remove secret %s of %s' "$name" "$package")"
  note "$(t 'The value is deleted. The package cannot use it until it is set again.')"
  if [ -n "$confirmed" ]; then
    [ "$confirmed" = "$name" ] || fail "$(t 'The name does not match.')"
  elif [ "$yes" = 0 ]; then
    [ -t 0 ] || fail "$(t 'Removing needs a person at a terminal, --yes or --confirm-name <name>.')"
    confirm_name "$name" "$(t 'the secret')" || fail "$(t 'Not removed.')"
  fi
  erase "$package" "$name"
  ok "$(t 'Secret %s of %s is removed.' "$name" "$package")"
}

erase() {   # erase <package> <name>: the value wherever it is, and the link
  local path=$store/$1/$2 target
  if secret_in_vault "$path"; then
    target=$(readlink "$path")
    shred -n 1 -u -- "$target" 2>/dev/null || rm -f -- "$target"
  elif [ -f "$path" ]; then
    shred -n 1 -u -- "$path" 2>/dev/null || true
  fi
  rm -f -- "$path"
  rmdir "$store/$1" 2>/dev/null || true
  record removed "$1" "$2"
}

cmd_check() {   # what hs sys pkg plan|start secret-set asks before it says anything
  local kind vault=none
  [ $# -eq 2 ] || exit 1
  need_words "$1" "$2"
  kind=$(kind_of "$1" "$2")
  [ -n "$kind" ] || return 0
  if vault_configured; then vault=open; vault_is_open || vault=closed; fi
  printf '%s\t%s\t%s\n' "$kind" "$(state_of "$1" "$2")" "$vault"
}

cmd_drop() {
  local name
  need_words "${1:-}"
  if [ -n "$(locked_names "$1")" ]; then vault_locked_note >&2; exit 1; fi
  while IFS= read -r name; do erase "$1" "$name"; done < <(names "$1")
}

cmd_grant() {
  local name kind state
  need_words "${1:-}"
  while IFS=$'\t' read -r name kind; do
    valid_name "$name" || continue
    state=$(state_of "$1" "$name")
    if [ "$state" = ok ]; then
      printf '%s\tok\t%s\n' "$name" "$store/$1/$name"
      record handed-over "$1" "$name"
    else
      printf '%s\t%s\t-\n' "$name" "$state"
    fi
  done < <(declared "$1")
}

# folders that a killed call left behind: <package>.<pid>.<random>, removed when that process is gone
sweep() {
  local d pid
  for d in "$cred_root"/*.*.*; do
    [ -d "$d" ] || continue
    pid=${d%.*}; pid=${pid##*.}
    [[ "$pid" =~ ^[0-9]+$ ]] && [ ! -d "/proc/$pid" ] && rm -rf -- "$d"
  done
  return 0
}
new_folder() {   # new_folder <package> <owner pid>: prints the folder
  ( umask 077; mkdir -p "$cred_root" )
  chmod 700 "$cred_root"
  sweep
  mktemp -d "$cred_root/$1.$2.XXXXXX"
}
fill() {   # fill <package> <folder>: copies every ok secret into it, prints name TAB state
  local name state file
  while IFS=$'\t' read -r name state file; do
    if [ "$state" = ok ]; then
      ( umask 077; cat -- "$file" > "$2/secret-$name" )
    fi
    printf '%s\t%s\n' "$name" "$state"
  done < <(cmd_grant "$1")
}

cmd_open() {   # the folder belongs to the caller (its pid is in the name)
  local dir
  need_words "${1:-}"
  dir=$(new_folder "$1" "$PPID")
  printf 'dir\t%s\n' "$dir"
  fill "$1" "$dir"
}

cmd_run() {
  local package=${1:-} dir rc=0
  need_words "$package"
  [ "${2:-}" = -- ] && [ $# -ge 3 ] || fail "$(t 'Usage: pkg-secret.sh run <package> -- <command>')"
  shift 2
  dir=$(new_folder "$package" "$$")
  folder=$dir
  trap 'rm -rf -- "$folder"' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  fill "$package" "$dir" >/dev/null
  CREDENTIALS_DIRECTORY=$dir "$@" || rc=$?
  return "$rc"
}

verb=${1:-}
[ $# -eq 0 ] || shift
case "$verb" in
  set)      cmd_set "$@" ;;
  list)     cmd_list "$@" ;;
  remove)   cmd_remove "$@" ;;
  names)    need_words "${1:-}"; names "$1" ;;
  locked)   need_words "${1:-}"; locked_names "$1" ;;
  drop)     cmd_drop "$@" ;;
  check)    cmd_check "$@" ;;
  declared) need_words "${1:-}"; declared "$1" ;;
  grant)    cmd_grant "$@" ;;
  open)     cmd_open "$@" ;;
  run)      cmd_run "$@" ;;
  *)        say "usage: hs pkg secret set <package> <name> | list [<package>] | remove <package> <name>"; exit 1 ;;
esac

# shellcheck shell=bash
# front_stays_bash <list file> <typed words...>: true when the typed words start with a command of scripts/lib/front-stays-bash.txt, which
# never goes through the Rust front (ADR 0033 D12). An unreadable list counts as "stays": nothing goes to Rust that cannot be checked.
front_stays_bash() {
  local list=$1 line w i ok
  local -a words typed
  shift
  typed=("$@")
  [ -r "$list" ] || return 0
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in ''|'#'*) continue ;; esac
    read -ra words <<<"$line"
    [ "${#words[@]}" -le "${#typed[@]}" ] || continue
    ok=1
    for ((i = 0; i < ${#words[@]}; i++)); do
      w=${words[$i]}
      [ "$w" = '*' ] || [ "$w" = "${typed[$i]}" ] || { ok=0; break; }
    done
    [ "$ok" = 1 ] && return 0
  done < "$list"
  return 1
}

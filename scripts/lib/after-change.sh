# shellcheck shell=bash
# after_change <typed words> <exit code> <flags> <row path>: what the shell dispatcher does after a command whose row has the flag `changes`
# (the tail of scripts/lib/hs.sh): the live state of the areas it changed is read again (every `topic:` flag, else `system`; a package's own
# topics for an `ext` row), and who did what is recorded (scripts/lib/audit.sh). The launcher (hs-command.nix) calls it after it has run
# the plan of `hobnix front` for such a row, so both ways leave the same traces; tests/front-launcher.sh compares them.
after_change() {
  local typed=$1 rc=$2 flags=$3 path=$4 w
  local -a topics=()
  . "${BASH_SOURCE[0]%/*}/live.sh"
  for w in ${flags//,/ }; do case "$w" in topic:*) topics+=("event:area.${w#topic:}") ;; esac; done
  [ "${#topics[@]}" -gt 0 ] || topics=(event:area.system)
  # also after a failure: a half-done change leaves a changed state (docs/adr/0005-events.md, rule 8)
  live_refresh "${topics[@]}"
  . "${BASH_SOURCE[0]%/*}/audit.sh"
  audit_record "$typed" "$rc" "$flags"
  case "$path" in "ext "*) w=${path#ext }; live_refresh "@ext-${w%% *}" ;; esac
  return 0
}

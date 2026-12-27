#!/usr/bin/env bash
# Program first (ADR 0034) for what the hs commands only read: the Rust core's `hobnix` (HOBNIX_BIN, else hobnix on the PATH) answers
# with the machine lines and the script renders them. 1 when there is no program or it fails: the script then reads it all itself.
program_read() {   # program_read <scripts dir> <words...>: the program's lines on stdout
  local scripts hn out
  scripts=$(cd "$1" && pwd)
  shift
  hn=${HOBNIX_BIN:-$(command -v hobnix 2>/dev/null || true)}
  [ -n "$hn" ] && [ -x "$hn" ] && out=$(HS_SCRIPTS=${HS_SCRIPTS:-$scripts} "$hn" "$@" 2>/dev/null) || return 1
  [ -z "$out" ] || printf '%s\n' "$out"
}

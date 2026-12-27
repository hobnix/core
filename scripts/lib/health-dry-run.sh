#!/usr/bin/env bash
# The dry run of the health check for the scripts that only read it (hs doctor, hs report). Program first (ADR 0034): the Rust core's
# `hobnix health --dry-run` (HOBNIX_BIN, else hobnix on the PATH), and health-check.sh --dry-run when there is no program or it fails.
# Both say the same (tests/health-dry-run-rust.sh). Nothing is sent either way.
health_dry_run() {   # health_dry_run <scripts dir>: the lines on stdout; the exit status of whoever answered
  local scripts hn out
  scripts=$(cd "$1" && pwd)
  hn=${HOBNIX_BIN:-$(command -v hobnix 2>/dev/null || true)}
  if [ -n "$hn" ] && [ -x "$hn" ] && out=$(HS_SCRIPTS=${HS_SCRIPTS:-$scripts} "$hn" health --dry-run 2>/dev/null); then
    printf '%s\n' "$out"
    return 0
  fi
  bash "$scripts/health-check.sh" --dry-run
}

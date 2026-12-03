# shellcheck shell=bash
# The first lines of every fake incus of the tests (fake_incus in tests/lib.sh writes it), sourced with the fake's arguments (#1339, ADR 0038
# JR28). A command that changes an instance is refused unless it came through `ict` (HS_ILOCK_VIA=1): what changes one is read by
# scripts/lib/incus-targets.sh, which follows the definition of scripts/dev/instance_lock_scan.py (tests/incus-targets.sh compares them).
# Reads pass, and so does a form that cannot be told: ict refuses those itself, and the scan test judges the raw ones.
# A refusal is also written to incus_guard_log (set by the fake), and finish of tests/lib.sh fails on it: a script that ignores the exit
# status of the call cannot hide it.
if [ "${HS_ILOCK_VIA:-}" != 1 ]; then
  # shellcheck source=scripts/lib/incus-targets.sh
  . "${BASH_SOURCE[0]%/*}/../scripts/lib/incus-targets.sh"
  if ilock_targets "$@" && { ilock_changes_all || [ ${#ilock_targets_found[@]} -gt 0 ]; }; then
    printf 'incus %s\n' "$*" >> "${incus_guard_log:?set by the fake}"
    printf 'fake incus: this change of an instance did not come through ict (scripts/lib/ilock.sh): incus %s\n' "$*" >&2
    exit 1
  fi
fi

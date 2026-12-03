# shellcheck shell=bash
# The first lines of every fake incus of the tests (fake_incus in tests/lib.sh writes it), sourced with the fake's arguments (#1339, ADR 0038
# JR28). A command that changes an instance is refused unless it came through `ict` (HS_ILOCK_VIA=1): what changes one is read by
# scripts/lib/incus-targets.sh, which follows the definition of scripts/dev/instance_lock_scan.py (tests/incus-targets.sh compares them).
# Reads pass, and so does a form that cannot be told (ilock_why says why): ict refuses those itself, and the scan test judges the raw ones.
# It fails closed: when the library cannot be read or does not answer as it should, every call is refused.
# A refusal is also written to incus_guard_log (set by the fake), and finish of tests/lib.sh fails on it: a script that ignores the exit
# status of the call cannot hide it. Test knob: HS_TEST_INCUS_TARGETS (another library, for the test of this guard: tests/incus-guard.sh).
if [ "${HS_ILOCK_VIA:-}" != 1 ]; then
  incus_guard_why=""
  # shellcheck source=scripts/lib/incus-targets.sh
  if ! . "${HS_TEST_INCUS_TARGETS:-${BASH_SOURCE[0]%/*}/../scripts/lib/incus-targets.sh}" 2>/dev/null ||
    ! declare -F ilock_targets ilock_changes_all >/dev/null; then
    incus_guard_why="the library that reads incus commands could not be loaded"
  else
    ilock_why=""
    ilock_targets "$@"
    case "$?:${ilock_why:+told}" in
      0:) if ilock_changes_all || [ ${#ilock_targets_found[@]} -gt 0 ]; then
            incus_guard_why="this change of an instance did not come through ict (scripts/lib/ilock.sh)"
          fi ;;
      1:told) ;;   # cannot be told: not judged here
      *) incus_guard_why="the library that reads incus commands gave no answer" ;;
    esac
  fi
  if [ -n "$incus_guard_why" ]; then
    printf 'incus %s\n' "$*" >> "${incus_guard_log:?set by the fake}"
    printf 'fake incus: %s: incus %s\n' "$incus_guard_why" "$*" >&2
    exit 1
  fi
fi

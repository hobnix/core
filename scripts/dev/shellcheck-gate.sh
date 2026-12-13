#!/usr/bin/env bash
# The warning-level gate (ADR 0035, issue #1448): a shell file has no shellcheck finding. There is no baseline file and no suppression:
# a disable comment for shellcheck fails the check as well. Where code cannot follow a rule, the rule says where it applies
# (.claude/rules/shell.md, "Variables that cross a source"). CI runs it on the shell files a pull request changed and on every file after a merge.
#   scripts/dev/shellcheck-gate.sh [--root DIR] [FILE...]    check these files (no FILE: every shell file)
# Exit 0: nothing found. Exit 1: findings (printed as FILE:LINE:COL: message) or a disable comment. Exit 2: shellcheck is missing or a wrong option.
set -uo pipefail
here=$(dirname "$0"); . "$here/../lib/ui.sh"
root=$(cd "$here/../.." && pwd); files=()
while [ $# -gt 0 ]; do
  case "$1" in
    --root) root=$2; shift 2 ;;
    -*) say "usage: shellcheck-gate.sh [--root DIR] [FILE...]"; exit 2 ;;
    *) files+=("$1"); shift ;;
  esac
done
command -v shellcheck >/dev/null 2>&1 || { warn "$(t 'shellcheck is not installed.')"; exit 2; }
cd "$root" || exit 2
if [ ${#files[@]} -eq 0 ]; then
  # the same list as the "errors only" step of .github/workflows/ci.yml
  for f in scripts/*.sh scripts/lib/*.sh scripts/recipes/*.sh vps/*.sh tests/*.sh; do [ -f "$f" ] && files+=("$f"); done
fi

rc=0
for f in "${files[@]}"; do
  [ -f "$f" ] || continue
  found=$(shellcheck -x -S warning -f gcc "$f" 2>/dev/null | grep ': \(warning\|error\):')
  if [ -n "$found" ]; then printf '%s\n' "$found"; rc=1; fi
  if grep -nE '^[[:space:]]*#[[:space:]]*shellcheck[[:space:]]+disable' "$f" >/dev/null 2>&1; then
    warn "$f: $(t 'a shellcheck disable comment is not allowed (ADR 0035): change the code, or the rule where it applies')"; rc=1
  fi
done
if [ "$rc" = 0 ]; then ok "$(t 'Shellcheck finds nothing at warning level.')"; else
  note "$(t 'Fix the findings (shellcheck -x -S warning FILE); no baseline and no suppression is allowed.')"
fi
exit "$rc"

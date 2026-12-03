#!/usr/bin/env bash
# Install the git hooks of this repository (git hooks are not versioned). Run once per clone:
#   bash scripts/dev/install-guards.sh
# pre-commit: refuses commits in the primary checkout; worktrees are not affected. Override: HS_ALLOW_PRIMARY=1 git commit ...
# commit-msg: refuses AI attribution lines (scripts/dev/ai-attribution-check.sh; CLAUDE.md "Git").
set -eu
common=$(git rev-parse --git-common-dir)
failed=0

# install <hook name> <marker>; the hook text comes on stdin. A hook that is not ours is left alone.
install() {
  local hook="$common/hooks/$1"
  if [ -e "$hook" ] && ! grep -q "$2" "$hook"; then
    echo "$hook already exists and is not ours; add the check by hand" >&2; failed=1; cat >/dev/null; return
  fi
  cat > "$hook"
  chmod +x "$hook"
  echo "installed $hook"
}

install pre-commit hobnix-primary-guard <<'HOOK'
#!/bin/sh
# hobnix-primary-guard: no commits in the primary checkout (agents and people work in worktrees).
[ "${HS_ALLOW_PRIMARY:-}" = 1 ] && exit 0
if [ "$(cd "$(git rev-parse --absolute-git-dir)" && pwd)" = "$(cd "$(git rev-parse --git-common-dir)" && pwd)" ]; then
  echo "Commit refused: this is the primary checkout. Use a worktree (git worktree add ...). Override: HS_ALLOW_PRIMARY=1" >&2
  exit 1
fi
HOOK

install commit-msg hobnix-attribution-guard <<'HOOK'
#!/bin/sh
# hobnix-attribution-guard: no AI attribution lines in commit messages. A branch older than the check has no script: nothing to do.
check="$(git rev-parse --show-toplevel)/scripts/dev/ai-attribution-check.sh"
[ -f "$check" ] || exit 0
exec bash "$check" --message "$1"
HOOK

exit "$failed"

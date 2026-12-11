#!/usr/bin/env bash
# No AI attribution in commits or pull requests (CLAUDE.md "Git"): no Co-Authored-By trailer naming an AI tool, no "Generated with <tool>"
# footer, no Claude session link. Claude Code is told so by `attribution` in .claude/settings.json; this check catches what slips through.
# Usage:
#   ai-attribution-check.sh <base-sha> [head-sha]   every commit message in base..head (head defaults to HEAD)
#   ai-attribution-check.sh --message <file>        one commit message (the commit-msg hook from install-guards.sh)
#   ai-attribution-check.sh --body <file>           a pull request description (.github/workflows/attribution.yml)
# Exit 0 = clean, 1 = attribution found, 2 = bad usage.
set -euo pipefail

tools='claude|anthropic|openai|chatgpt|gpt-?[0-9]|copilot|codex|gemini|cursor|aider|devin|windsurf|codeium'
patterns=(
  "^co-authored-by:.*($tools)"
  "^[^[:alnum:]]*generated (with|by) [^[:alnum:]]*($tools)"
  'claude\.ai/code/session'
)

# Prints the offending lines of stdin, each prefixed with $1; returns 1 when there was one. Comment lines (#) are ignored.
scan() {
  local label=$1 line hit=0 p
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in '#'*) continue ;; esac
    for p in "${patterns[@]}"; do
      if printf '%s\n' "$line" | grep -qiE -- "$p"; then
        echo "$label: $line"; hit=1; break
      fi
    done
  done
  return "$hit"
}

hint() {
  cat <<'MSG'

AI attribution found. This repository has no Co-Authored-By or "generated with" lines about any AI tool and no session links in commits
or pull requests (CLAUDE.md, rule "Git"). Remove the lines above.
Fix the last commit:   git commit --amend   (edit the message)
Fix a PR description:  edit it on GitHub; the check runs again.
Claude Code: `attribution` in .claude/settings.json keeps it from adding them.
MSG
}

case "${1:-}" in
  --message|--body)
    [ -f "${2:-}" ] || { echo "usage: ai-attribution-check.sh $1 <file>" >&2; exit 2; }
    label=commit; [ "$1" = --body ] && label="pull request"
    if ! scan "$label" < "$2"; then hint; exit 1; fi
    exit 0 ;;
  ''|-*) echo "usage: ai-attribution-check.sh <base-sha> [head-sha] | --message <file> | --body <file>" >&2; exit 2 ;;
esac

base=$1; head=${2:-HEAD}
git rev-parse -q --verify "$base^{commit}" >/dev/null || { echo "ai-attribution-check: unknown base commit: $base" >&2; exit 2; }
git rev-parse -q --verify "$head^{commit}" >/dev/null || { echo "ai-attribution-check: unknown head commit: $head" >&2; exit 2; }

bad=0 checked=0
while read -r sha; do
  [ -n "$sha" ] || continue
  checked=$((checked + 1))
  if ! git log -1 --format=%B "$sha" | scan "$(git log -1 --format='%h %s' "$sha")"; then
    echo "::error title=AI attribution::$(git log -1 --format='%h %s' "$sha")"
    bad=$((bad + 1))
  fi
done < <(git rev-list --no-merges "$base..$head")

if [ "$bad" -gt 0 ]; then hint; exit 1; fi
echo "AI attribution check passed: $checked commit(s) checked."

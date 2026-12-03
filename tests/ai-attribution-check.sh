#!/usr/bin/env bash
# scripts/dev/ai-attribution-check.sh: AI attribution lines fail a commit range, a commit message and a pull request description; a
# message that only talks about the rule passes. install-guards.sh installs the commit-msg hook and leaves a foreign hook alone.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"

CHECK=$SCRIPTS/dev/ai-attribution-check.sh
msg() { printf '%s\n' "$@" > "$WORK/msg"; }
rc_of() { set +e; "$@" >/dev/null 2>&1; local rc=$?; set -e; echo "$rc"; }

msg "web: fix the plan dialog" "" "Signed-off-by: A Person <a@example.org>"
check_eq "clean message passes" 0 "$(rc_of bash "$CHECK" --message "$WORK/msg")"
msg "fix" "" "Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>"
check_eq "Co-Authored-By Claude fails" 1 "$(rc_of bash "$CHECK" --message "$WORK/msg")"
msg "fix" "" "co-authored-by: GitHub Copilot <copilot@github.com>"
check_eq "Co-Authored-By another tool fails, any case" 1 "$(rc_of bash "$CHECK" --message "$WORK/msg")"
msg "fix" "" "Co-Authored-By: Jane Doe <jane@example.org>"
check_eq "Co-Authored-By a person passes" 0 "$(rc_of bash "$CHECK" --message "$WORK/msg")"
msg "Summary" "" "🤖 Generated with [Claude Code](https://claude.com/claude-code)"
check_eq "generated-with footer in a PR body fails" 1 "$(rc_of bash "$CHECK" --body "$WORK/msg")"
msg "Summary" "" "https://claude.ai/code/session_01abc"
check_eq "session link fails" 1 "$(rc_of bash "$CHECK" --body "$WORK/msg")"
msg 'docs: the rule forbids "generated with" lines about any AI tool and Co-Authored-By trailers'
check_eq "text about the rule passes" 0 "$(rc_of bash "$CHECK" --message "$WORK/msg")"
msg "fix" "# Co-Authored-By: Claude <noreply@anthropic.com>"
check_eq "a comment line of the commit editor is ignored" 0 "$(rc_of bash "$CHECK" --message "$WORK/msg")"
check_eq "missing file is a usage error" 2 "$(rc_of bash "$CHECK" --message "$WORK/nope")"

R=$WORK/repo
git init -q "$R"
commit() { git -C "$R" -c user.name=T -c user.email=t@example.org -c commit.gpgsign=false commit -q --allow-empty -m "$1"; }
commit base
commit "$(printf 'good change\n\nSigned-off-by: T <t@example.org>')"
check_eq "clean range passes" 0 "$(cd "$R" && rc_of bash "$CHECK" HEAD~1 HEAD)"
commit "$(printf 'bad change\n\nCo-Authored-By: Claude <noreply@anthropic.com>')"
out=$(cd "$R" && bash "$CHECK" HEAD~2 HEAD 2>&1 || true)
check_match "range names the bad commit" 'bad change: Co-Authored-By: Claude' "$out"

# install-guards.sh: both hooks, and a foreign commit-msg hook is kept
G=$WORK/guards
git init -q "$G"
out=$(cd "$G" && bash "$SCRIPTS/dev/install-guards.sh" 2>&1)
check "commit-msg hook installed" grep -q hobnix-attribution-guard "$G/.git/hooks/commit-msg"
check "pre-commit hook installed" grep -q hobnix-primary-guard "$G/.git/hooks/pre-commit"
printf '#!/bin/sh\necho mine\n' > "$G/.git/hooks/commit-msg"
check_eq "a foreign hook makes it fail" 1 "$(cd "$G" && rc_of bash "$SCRIPTS/dev/install-guards.sh")"
check "the foreign hook is kept" grep -q mine "$G/.git/hooks/commit-msg"

finish

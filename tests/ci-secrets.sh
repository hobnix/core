#!/usr/bin/env bash
# The workflows of this repository that run for a pull request hand branch code no secret (ADR 0055 V13). Reads the YAML files only;
# no root, no server, no network.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
WF="$SCRIPTS/../.github/workflows"
push_only="github.event_name == 'push' && (github.ref == 'refs/heads/develop' || startsWith(github.ref, 'refs/tags/')) && secrets.CACHIX_AUTH_TOKEN || ''"

echo "-- pull request workflows"
for f in "$WF"/*.yml; do
  grep -qE '^  (pull_request|pull_request_target|merge_group):' "$f" || continue
  name=${f##*/}
  # every line that names a secret, comments aside, must be the one expression that is empty outside a push to develop or a tag
  check_eq "$name: no secret for a pull request run" "" "$(grep -vE '^[[:space:]]*#' "$f" | grep -E 'secrets[.[]|secrets: *inherit' | grep -vF "\${{ $push_only }}" || true)"
  check "$name: sets the permissions of its token" grep -q '^permissions:' "$f"
  check_eq "$name: no pull_request_target" "" "$(grep -E '^  pull_request_target:' "$f" || true)"
done

echo "-- a job with a write token runs the base branch's scripts"
check "attribution.yml checks out the base" grep -qF 'ref: ${{ github.event.pull_request.base.sha }}' "$WF/attribution.yml"
check_eq "attribution.yml does not check out the head" "" "$(grep -E '^[[:space:]]+ref: .*head' "$WF/attribution.yml" || true)"

echo "-- the review that holds a token runs no branch code"
R=$WF/claude-review.yml
check "claude-review.yml starts from workflow_run, so the default branch provides it" grep -qE '^  workflow_run:' "$R"
check_eq "claude-review.yml does not check out the head" "" "$(grep -E '^[[:space:]]+ref:|gh pr checkout|git fetch' "$R" || true)"
check "claude-review.yml gives Claude reading tools only" grep -qF -- '--tools "Read,Grep,Glob"' "$R"
check_eq "claude-review.yml allows no further tool" "" "$(grep -E -- '--allowedTools|--dangerously' "$R" || true)"
check_eq "claude-review.yml: the job with the token cannot write" "" "$(sed -n '/^  review:/,/^  comment:/p' "$R" | grep -E ': write' || true)"
finish

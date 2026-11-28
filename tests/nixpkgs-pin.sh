#!/usr/bin/env bash
# The nixpkgs pin (config/nixpkgs-pin.toml, scripts/dev/nixpkgs-pin.sh): reading, the malformed file, bump to a given revision, and that the
# real file is well formed and written in one place only. No root, no network (bump --rev needs none).
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
P="bash $SCRIPTS/dev/nixpkgs-pin.sh"
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
A=1111111111111111111111111111111111111111
B=2222222222222222222222222222222222222222
printf '# comment\nchannel = "nixos-26.05"\nrev = "%s"\n' "$A" > "$T/pin.toml"
export HS_NIXPKGS_PIN_FILE=$T/pin.toml

check_eq "get channel" "nixos-26.05" "$($P get channel)"
check_eq "get rev" "$A" "$($P get rev)"
check_eq "get url" "https://github.com/NixOS/nixpkgs/archive/$A.tar.gz" "$($P get url)"
check_eq "github-env" "NIXPKGS_REV=$A NIXPKGS_CHANNEL=nixos-26.05" "$($P github-env | paste -sd' ')"
check_eq "bump to a given revision prints old and new" "$A $B" "$($P bump --rev $B)"
check_eq "the file holds the new revision, the comment stays" "$B 1" "$($P get rev) $(grep -c '^# comment' "$T/pin.toml")"
check_eq "bump to the same revision changes nothing" "unchanged" "$($P bump --rev $B)"
if $P bump --rev nothex >/dev/null 2>&1; then fail "a malformed revision was accepted"; else pass "a malformed revision is refused"; fi
printf 'channel = "stable"\nrev = "%s"\n' "$A" > "$T/pin.toml"
if $P get rev >/dev/null 2>&1; then fail "a malformed channel was accepted"; else pass "a malformed channel is refused"; fi
printf 'channel = "nixos-26.05"\n' > "$T/pin.toml"
if $P get rev >/dev/null 2>&1; then fail "a missing revision was accepted"; else pass "a missing revision is refused"; fi
printf 'channel = "nixos-26.05"\nrev = "%s"\n' "$A" > "$T/pin.toml"
# the toolchain follows the rustc of the pin (HS_NIXPKGS_RUSTC stands in for the nix evaluation)
printf '# keep\n[toolchain]\nchannel = "1.95.0"\ncomponents = ["clippy"]\n' > "$T/tc.toml"
export HS_RUST_TOOLCHAIN_FILE=$T/tc.toml
check_eq "toolchain-check passes when the channel is the rustc of the pin" 0 "$(HS_NIXPKGS_RUSTC=1.95.0 $P toolchain-check >/dev/null 2>&1; echo $?)"
check_eq "toolchain-check fails when they differ" 1 "$(HS_NIXPKGS_RUSTC=1.96.1 $P toolchain-check >/dev/null 2>&1; echo $?)"
check_eq "toolchain-sync prints old and new" "1.95.0 1.96.1" "$(HS_NIXPKGS_RUSTC=1.96.1 $P toolchain-sync)"
check_eq "the toolchain file holds the new channel, the rest stays" 'channel = "1.96.1" 1 1' \
  "$(grep '^channel' "$T/tc.toml") $(grep -c '^# keep' "$T/tc.toml") $(grep -c '^components' "$T/tc.toml")"
check_eq "toolchain-sync to the same version changes nothing" "unchanged" "$(HS_NIXPKGS_RUSTC=1.96.1 $P toolchain-sync)"
if HS_NIXPKGS_RUSTC=stable $P toolchain-sync >/dev/null 2>&1; then fail "a version that is not x.y.z was written"; else pass "a version that is not x.y.z is refused"; fi
unset HS_NIXPKGS_PIN_FILE HS_RUST_TOOLCHAIN_FILE
check "the real pin file is well formed and written in one place only" $P check
# the weekly bump (.github/workflows/nixpkgs-bump.yml): its first step runs here as written, with a fake gh in place of GitHub
W=.github/workflows/nixpkgs-bump.yml
sed -n '/- name: Check BUMP_TOKEN/,/- name: Which branch/p' "$W" | sed -n '/run: |/,$p' | sed '1d;$d;s/^          //' > "$T/token-step.sh"
mkdir "$T/bin"
cat > "$T/bin/gh" <<'FAKE'
#!/bin/sh
[ -z "${FAKE_GH_LOG:-}" ] || printf '%s\n' "$*" >> "$FAKE_GH_LOG"
if [ "$1 $2" = "pr list" ] && [ -n "${FAKE_PRS:-}" ]; then printf '%s\n' "$FAKE_PRS"; fi
exit "${FAKE_GH_EXIT:-0}"
FAKE
chmod +x "$T/bin/gh"
token_step() { PATH="$T/bin:$PATH" GITHUB_REPOSITORY=o/r GH_TOKEN="$1" FAKE_GH_EXIT="$2" bash -e "$T/token-step.sh" 2>&1; }
out=$(token_step "" 0); code=$?
check_eq "without BUMP_TOKEN the bump fails and says so" "1 1" "$code $(grep -c 'title=BUMP_TOKEN is missing' <<<"$out")"
out=$(token_step not-a-real-token 1); code=$?
check_eq "a token that GitHub refuses fails the bump; its value is not printed" "1 1 0" \
  "$code $(grep -c 'title=BUMP_TOKEN does not work' <<<"$out") $(grep -c 'not-a-real-token' <<<"$out")"
out=$(token_step not-a-real-token 0); code=$?
check_eq "a working token passes without output" "0 " "$code $out"
if grep -qE 'github\.token|secrets\.GITHUB_TOKEN' "$W"; then fail "the bump falls back to GITHUB_TOKEN"; else pass "the bump never falls back to GITHUB_TOKEN"; fi
# the DCO check must pass the bump's commit: a bot, by the author the workflow sets
bot_name=$(sed -n 's/^ *git config user\.name "\(.*\)"$/\1/p' "$W")
bot_email=$(sed -n 's/^ *bot_email="\(.*\)"$/\1/p' "$W")
check_eq "the bump commits with the email it checks old branches for" "1 41898282+github-actions[bot]@users.noreply.github.com" \
  "$(grep -c '^ *git config user\.email "\$bot_email"$' "$W") $bot_email"
git init -q "$T/dco"
as_bot() { git -C "$T/dco" -c user.name="$bot_name" -c user.email="$bot_email" -c commit.gpgsign=false commit -q --allow-empty -m "$1"; }
as_bot base; as_bot "chore: move the nixpkgs pin"
check_eq "the DCO check exempts the commit of the bump" "DCO check passed: 0 commit(s) signed off, 1 bot commit(s) exempt (merge commits are not checked)." \
  "$(cd "$T/dco" && bash "$SCRIPTS/dev/dco-check.sh" HEAD~1 HEAD)"
# the step "Open the pull request" as written, with a bare repository as origin and the fake gh: what it deletes or pushes over
sed -n '/- name: Open the pull request/,$p' "$W" | sed -n '/run: |/,$p' | sed '1d;s/^          //' |
  sed -e "s/\${{ steps\.pin\.outputs\.result }}/$A $B/" -e 's/\${{ steps\.rust\.outputs\.[a-z]* }}/unchanged/' > "$T/pr-step.sh"
if grep -qF '${{' "$T/pr-step.sh"; then fail "the test left an expression of the step unfilled"; else pass "every expression of the step is filled in"; fi
# one line for each place that gets the token (a step, or empty for the lines above the steps): does it call gh, does it name repository code
token_places=$(awk '
  function flush() {
    if (block ~ /secrets\.BUMP_TOKEN/) print name ": " (block ~ /gh (api|pr) / ? "gh" : "no gh") ", " (block ~ /scripts\// ? "repo code" : "clean")
    block = ""; name = ""
  }
  /^      - / { flush() }
  /^      - name: / { name = substr($0, 15) }
  !/^ *#/ { block = block "\n" $0 }
  END { flush() }' "$W")
check_eq "only the steps that call gh see BUMP_TOKEN, and they run no repository code" \
  "Check BUMP_TOKEN: gh, clean"$'\n'"Open the pull request: gh, clean" "$token_places"
REAL_GIT=$(command -v git)
PERSON=person@example.org
OLD=chore/nixpkgs-pin-aaaaaaa      # the branch of an older bump
WEEK=chore/nixpkgs-pin-2222222     # the branch of the revision the step moves to
mkdir "$T/gitbin"
# a git that fails one subcommand (FAKE_GIT_FAIL), or lets a person push to FAKE_GIT_RACE right before the job's push to it
cat > "$T/gitbin/git" <<'FAKE'
#!/usr/bin/env bash
if [ "$1" = "${FAKE_GIT_FAIL:-}" ]; then echo "fake: git $1 fails" >&2; exit 128; fi
if [ "$1" = push ] && [ -n "${FAKE_GIT_RACE:-}" ] && [[ "$*" == *"$FAKE_GIT_RACE"* ]]; then bash "$FAKE_RACE_SCRIPT" "$FAKE_GIT_RACE"; fi
exec "$REAL_GIT" "$@"
FAKE
chmod +x "$T/gitbin/git"
# add_commit <branch> <author email> <committer email>: a commit on origin's branch (made from develop when it is not there yet)
cat > "$T/add-commit.sh" <<'SH'
o=$ORIGIN
parent=$("$REAL_GIT" -C "$o" rev-parse -q --verify "refs/heads/$1" || "$REAL_GIT" -C "$o" rev-parse refs/heads/develop)
commit=$(GIT_AUTHOR_NAME=a GIT_AUTHOR_EMAIL=$2 GIT_COMMITTER_NAME=c GIT_COMMITTER_EMAIL=$3 \
  "$REAL_GIT" -C "$o" commit-tree "$parent^{tree}" -p "$parent" -m "work of $2")
"$REAL_GIT" -C "$o" update-ref "refs/heads/$1" "$commit"
SH
printf 'bash "%s" "$1" %s %s\n' "$T/add-commit.sh" "$PERSON" "$PERSON" > "$T/race.sh"
export ORIGIN=$T/sim/origin.git REAL_GIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
add_commit() { bash "$T/add-commit.sh" "$@"; }
head_of() { git -C "$ORIGIN" rev-parse -q --verify "refs/heads/$1" || echo gone; }
new_origin() {  # origin with develop, and a checkout of it in which the pin has moved
  rm -rf "$T/sim"; mkdir -p "$T/sim/work/config" "$T/sim/work/rust"
  git init -q --bare "$ORIGIN"
  git init -q "$T/sim/work"
  (
    cd "$T/sim/work" || exit 1
    git config commit.gpgsign false
    echo pin > config/nixpkgs-pin.toml; echo toolchain > rust/rust-toolchain.toml
    git add .
    git -c user.name=p -c user.email=$PERSON commit -qm base
    git remote add origin "$ORIGIN"
    git push -q origin HEAD:refs/heads/develop
    echo moved > config/nixpkgs-pin.toml
  )
}
pr_step() {  # $1: the open bump pull requests, "number branch" per line; sets out and code
  : > "$T/gh.log"
  out=$(cd "$T/sim/work" && PATH="$T/gitbin:$T/bin:$PATH" FAKE_PRS="$1" FAKE_GH_LOG="$T/gh.log" FAKE_RACE_SCRIPT="$T/race.sh" \
    GITHUB_REPOSITORY=o/r BASE="${SIM_BASE:-develop}" CHANNEL=nixos-26.05 bash -e "$T/pr-step.sh" 2>&1); code=$?
}
gh_calls() { grep -cE "$1" "$T/gh.log"; }
week_is_new() { git -C "$ORIGIN" log -1 --format='%ae %ce %s' "refs/heads/$WEEK"; }
NEW_COMMIT="$bot_email $bot_email chore: move the nixpkgs pin of nixos-26.05 to 2222222"

new_origin; add_commit $OLD "$bot_email" "$bot_email"; pr_step "7 $OLD"
check_eq "an old branch with only the job's commits is deleted and its pull request closed" "0 gone 1 1" \
  "$code $(head_of $OLD) $(gh_calls '^pr comment 7 ') $(gh_calls '^pr close 7$')"
check_eq "and the new branch is pushed and its pull request opened" "$NEW_COMMIT 1" "$(week_is_new) $(gh_calls '^api repos/o/r/pulls ')"

new_origin; add_commit $OLD "$bot_email" "$bot_email"; add_commit $OLD $PERSON $PERSON; add_commit $OLD "$bot_email" "$bot_email"
kept=$(head_of $OLD); pr_step "7 $OLD"
check_eq "an old branch with a person's commit stays, its pull request too; the new one is opened" "0 $kept 0 1" \
  "$code $(head_of $OLD) $(gh_calls '^pr (close|comment) ') $(gh_calls '^api repos/o/r/pulls ')"
check_eq "the log says what was left alone and why" 1 "$(grep -c "left alone::#7, branch $OLD: it has commits that are not this job's alone" <<<"$out")"

second=chore/nixpkgs-pin-bbbbbbb
new_origin; add_commit $OLD $PERSON $PERSON; add_commit $second "$bot_email" "$bot_email"; kept=$(head_of $OLD); pr_step "7 $OLD"$'\n'"8 $second"
check_eq "of two old branches the person's stays and the job's one after it is still replaced" "0 $kept gone 0 1" \
  "$code $(head_of $OLD) $(head_of $second) $(gh_calls '^pr close 7$') $(gh_calls '^pr close 8$')"

new_origin; add_commit $OLD "$bot_email" $PERSON; kept=$(head_of $OLD); pr_step "7 $OLD"
check_eq "a commit of the job that a person amended (their committer) is kept" "0 $kept 0" "$code $(head_of $OLD) $(gh_calls '^pr (close|comment) ')"

new_origin; add_commit $OLD $PERSON "$bot_email"; kept=$(head_of $OLD); pr_step "7 $OLD"
check_eq "a person's commit that the job committed (their author) is kept" "0 $kept 0" "$code $(head_of $OLD) $(gh_calls '^pr (close|comment) ')"

new_origin; add_commit $OLD "x$bot_email" "x$bot_email"; kept=$(head_of $OLD); pr_step "7 $OLD"
check_eq "an email that only contains the job's one is not the job's" "0 $kept 0" "$code $(head_of $OLD) $(gh_calls '^pr (close|comment) ')"

new_origin; add_commit $OLD $PERSON $PERSON; kept=$(head_of $OLD); SIM_BASE=$OLD pr_step "7 $OLD"
check_eq "an old branch that is the base of the run is kept, whoever wrote on it" "0 $kept 0" \
  "$code $(head_of $OLD) $(gh_calls '^pr (close|comment) ')"

new_origin; add_commit $WEEK "$bot_email" "$bot_email"; pr_step ""
check_eq "this week's branch left behind by a failed run is replaced" "0 $NEW_COMMIT 1" "$code $(week_is_new) $(gh_calls '^api repos/o/r/pulls ')"

new_origin; add_commit $OLD "$bot_email" "$bot_email"; add_commit $WEEK $PERSON $PERSON
kept="$(head_of $OLD) $(head_of $WEEK)"; pr_step "7 $OLD"
check_eq "a person's commit on this week's branch: nothing is pushed over, deleted, closed or opened" "0 $kept 0" \
  "$code $(head_of $OLD) $(head_of $WEEK) $(gh_calls '^(pr (close|comment)|api) ')"
check_eq "the log says that this week's branch was left alone" 1 "$(grep -c "This week's bump branch is left alone::$WEEK: it has commits" <<<"$out")"

for broken in ls-remote fetch rev-parse log; do
  new_origin; add_commit $OLD "$bot_email" "$bot_email"; add_commit $WEEK "$bot_email" "$bot_email"
  kept="$(head_of $OLD) $(head_of $WEEK)"
  FAKE_GIT_FAIL=$broken pr_step "7 $OLD"
  check_eq "when git $broken fails, the run fails and nothing is touched" "1 $kept 0" \
    "$code $(head_of $OLD) $(head_of $WEEK) $(gh_calls '^(pr (close|comment)|api) ')"
done
# without a branch of this week's name the first check passes, so the failure happens at the old branch
for broken in fetch rev-parse log; do
  new_origin; add_commit $OLD "$bot_email" "$bot_email"; kept=$(head_of $OLD); FAKE_GIT_FAIL=$broken pr_step "7 $OLD"
  check_eq "when git $broken fails on an old branch only, it and its pull request stay; the new one is opened" "0 $kept 0 1 1" \
    "$code $(head_of $OLD) $(gh_calls '^pr (close|comment) ') $(gh_calls '^api repos/o/r/pulls ') $(grep -c "left alone::#7, branch $OLD: it could not be checked" <<<"$out")"
done

new_origin; add_commit $OLD "$bot_email" "$bot_email"; FAKE_GIT_RACE=$OLD pr_step "7 $OLD"
check_eq "a push to an old branch after the check: the lease keeps it, the pull request stays open" "0 $PERSON 0" \
  "$code $(git -C "$ORIGIN" log -1 --format=%ae "refs/heads/$OLD") $(gh_calls '^pr (close|comment) ')"

for existing in yes no; do
  new_origin; [ $existing = no ] || add_commit $WEEK "$bot_email" "$bot_email"
  FAKE_GIT_RACE=$WEEK pr_step ""
  check_eq "a push to this week's branch after the check (branch there before: $existing) is not overwritten" "1 $PERSON 0" \
    "$code $(git -C "$ORIGIN" log -1 --format=%ae "refs/heads/$WEEK") $(gh_calls '^api ')"
done
unset ORIGIN REAL_GIT GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM
# a line at column 0 inside a `run: |` block ends the block and becomes a top-level key; GitHub then rejects the whole file
stray=$(grep -nvE '^($|#|---|(name|run-name|on|permissions|env|defaults|concurrency|jobs):|[[:space:]])' .github/workflows/*.yml || true)
if [ -z "$stray" ]; then pass "every workflow file has only workflow keys at the top"; else printf '%s\n' "$stray"; fail "a workflow file has a stray line at column 0"; fi
finish

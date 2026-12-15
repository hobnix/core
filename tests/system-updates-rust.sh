#!/usr/bin/env bash
# hs sys system updates: the Rust operation (rust:system, hobnix_core::ops "system updates", the Git adapter of ADR 0047) and
# `system-updates.sh` side by side, on real checkouts made in the test. The contract of the row is stdout and the exit code: both must be the same,
# byte for byte.
# Not compared, because it cannot be done as a user without root:
#   - the run as the owner of the checkout (`sudo -H -u` in the script, the user and group of the owner in the program): the checkout here
#     belongs to the user of the test. The choice is a unit test of hobnix-core (system::git::tests), and a hardware step runs it as root on a
#     checkout of another user;
#   - the text on stderr of a refusal (the program puts "hobnix: " before its sentence).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, off Linux or without git, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v git >/dev/null 2>&1 || { echo "  skip  needs git"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_REPO
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null

answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then "$BASH" "$root/scripts/system-updates.sh" "$@" 2>/dev/null </dev/null; else "$bin" system "${@:-updates}" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust updates)"; }

echo "-- no checkout"
export HS_REPO=$WORK/none
same "a folder that does not exist"
mkdir -p "$HS_REPO"
same "a folder without .git"

echo "-- a checkout without an upstream"
mkdir -p "$WORK/plain"; git -C "$WORK/plain" init -q -b main; git -C "$WORK/plain" commit -q --allow-empty -m one
export HS_REPO=$WORK/plain
same "no upstream"

echo "-- a checkout behind its upstream"
git init -q --bare -b main "$WORK/origin.git"
git clone -q "$WORK/origin.git" "$WORK/repo" 2>/dev/null
git -C "$WORK/repo" checkout -q -b main 2>/dev/null
git -C "$WORK/repo" commit -q --allow-empty -m one
git -C "$WORK/repo" push -q -u origin main 2>/dev/null
git clone -q -b main "$WORK/origin.git" "$WORK/other" 2>/dev/null
git -C "$WORK/other" commit -q --allow-empty -m two
git -C "$WORK/other" commit -q --allow-empty -m three
git -C "$WORK/other" push -q origin main 2>/dev/null
export HS_REPO=$WORK/repo
same "not fetched yet: nothing new is known, no fetch time"
git -C "$WORK/repo" fetch -q
touch -d @1700000000 "$WORK/repo/.git/FETCH_HEAD"
same "two new commits after the fetch, the fetch time of the file"
check_eq "the fetch time is the one that was set" "1700000000" "$(answer rust updates | awk -F'\t' '$1=="fetched"{print $2}')"
git -C "$WORK/repo" commit -q --allow-empty -m local
same "one commit ahead and two behind"
git -C "$WORK/repo" reset -q --hard origin/main
same "even with the upstream"
rm -f "$WORK/repo/.git/FETCH_HEAD"
same "no FETCH_HEAD"
git -C "$WORK/repo" checkout -q --detach
same "a detached HEAD has no upstream"
git -C "$WORK/repo" checkout -q main
git -C "$WORK/repo" branch -q -m main feat@x 2>/dev/null; git -C "$WORK/repo" branch -q -u origin/main 2>/dev/null
same "a branch with an @ in its name"
check_eq "the reads fetched nothing" "0" "$(git -C "$WORK/repo" rev-list --count HEAD..origin/main)"

echo "-- a linked checkout (.git is a file)"
git -C "$WORK/repo" worktree add -q -b linked "$WORK/linked" origin/main 2>/dev/null
git -C "$WORK/linked" branch -q -u origin/main 2>/dev/null
export HS_REPO=$WORK/linked
same "a linked checkout"
git -C "$WORK/repo" fetch -q
touch -d @1700000500 "$WORK/repo/.git/FETCH_HEAD"
same "a linked checkout after a fetch of the main one: FETCH_HEAD of the common folder is not its own"

echo "-- no git program"
mkdir -p "$WORK/bin"; for tool in stat id dirname; do ln -sf "$(command -v $tool)" "$WORK/bin/$tool"; done
export HS_REPO=$WORK/repo
check_eq "git is not installed: nothing new" "$(PATH=$WORK/bin answer bash)" "$(PATH=$WORK/bin answer rust updates)"

echo "-- the words of the call"
check_eq "extra words are ignored" "$(answer bash extra)" "$(answer rust updates extra)"
check_eq "no word is a usage error" "1" "$("$bin" system >/dev/null 2>&1; echo $?)"
check_eq "another word is a usage error" "1" "$("$bin" system bogus >/dev/null 2>&1; echo $?)"
finish

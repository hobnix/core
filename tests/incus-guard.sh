#!/usr/bin/env bash
# tests/lib-incus-guard.sh, the start of every fake incus of the tests (#1339): a change that did not come through `ict` is refused and
# written down, a read passes, and it fails closed when the library that reads incus commands is broken. No root, no Incus.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! (( BASH_VERSINFO[0] >= 5 )); then skip "bash 5 is needed: incus-guard not run"; finish; exit $?; fi
unset HS_ILOCK_VIA HS_TEST_INCUS_TARGETS
fake_incus "$WORK/incus" <<'FAKE'
echo "ran $*" >> "$(dirname "$0")/ran.log"
FAKE
LOGF=$WORK/incus-refused.log
# call <env...> -- <incus arguments>: rc, what the fake ran, what the guard wrote down; both files start empty
call() {
  local envs=()
  while [ "$1" != -- ]; do envs+=("$1"); shift; done; shift
  : > "$WORK/ran.log"; : > "$LOGF"
  rc=0; env ${envs[@]+"${envs[@]}"} "$WORK/incus" "$@" 2>"$WORK/err" || rc=$?
  ran=$(cat "$WORK/ran.log"); logged=$(cat "$LOGF")
}

echo "-- a change without ict is refused and written down"
call -- stop web
check_eq "incus stop web: refused" "1" "$rc"
check_eq "and not run" "" "$ran"
check_eq "and written down" "incus stop web" "$logged"
check_match "the error names ict" "did not come through ict" "$(cat "$WORK/err")"

echo "-- a read passes"
call -- list
check_eq "incus list: runs" "0 ran list" "$rc $ran"
check_eq "and nothing is written down" "" "$logged"

echo "-- through ict (HS_ILOCK_VIA=1) the change passes"
call HS_ILOCK_VIA=1 -- stop web
check_eq "incus stop web with HS_ILOCK_VIA=1: runs" "0 ran stop web" "$rc $ran"
check_eq "and nothing is written down" "" "$logged"

echo "-- a broken library refuses every call"
printf 'return 1\n' > "$WORK/fails.sh"
printf 'ilock_targets() { return 2; }\nilock_changes_all() { false; }\n' > "$WORK/no-answer.sh"
printf ': # defines nothing\n' > "$WORK/empty.sh"
for lib in "$WORK/missing.sh" "$WORK/fails.sh" "$WORK/no-answer.sh" "$WORK/empty.sh"; do
  call "HS_TEST_INCUS_TARGETS=$lib" -- list
  check_eq "${lib##*/}: incus list is refused, not run, written down" "1  incus list" "$rc $ran $logged"
done

: > "$LOGF"   # the refusals above were wanted: finish fails on any left in this file
finish

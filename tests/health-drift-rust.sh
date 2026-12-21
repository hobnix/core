#!/usr/bin/env bash
# The configuration drift check of the health check that Rust has taken over (hobnix_core::health, `hobnix health problems`) and
# scripts/health-check.sh --list side by side, over real Git checkouts in the test folder (a bare upstream, a clone, a second clone that pushes) and
# last-rebuild-rev files. The script also runs the areas that are not ported; the test compares only the lines of the keys config:*. The contract is
# the key and the text of each problem, in the same order, byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - an upstream name that Revision::parse does not take (the script asks Git itself);
#   - a revision file that is not UTF-8 or a text with a tab in it (cut -f1,2 of the list cuts it).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, git or off Linux the test is skipped (77).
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL HS_BULK HS_POOLS_ROOT HS_MACHINE_CACHE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_ACK_FILE=$WORK/ack HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.org GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.org
export HS_REPO=$WORK/repo
AREAS='^config:'
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp"

compare() {   # compare <what> <number of problems>
  bash "$SCRIPTS/health-check.sh" --list </dev/null 2>/dev/null | cut -f1,2 | grep -aE "$AREAS" > "$WORK/sh.out" || true
  "$bin" health problems </dev/null 2>"$WORK/rs.err" | grep -aE "$AREAS" > "$WORK/rs.out" || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same: $1"
  else fail "differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 900) | rs $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$1: problems" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
}
g() { git -c init.defaultBranch=main "$@" >/dev/null 2>&1; }
fresh() {   # a bare upstream, the checkout and a second clone, all on main with one commit
  rm -rf "${WORK:?}/up.git" "${WORK:?}/repo" "${WORK:?}/other" "$HS_STATE_DIR/last-rebuild-rev"
  g init --bare "$WORK/up.git"
  g clone "$WORK/up.git" "$WORK/repo"
  echo one > "$WORK/repo/a"; g -C "$WORK/repo" add a; g -C "$WORK/repo" commit -m one; g -C "$WORK/repo" push -u origin HEAD:main
  g -C "$WORK/repo" branch --set-upstream-to=origin/main main || g -C "$WORK/repo" branch -u origin/main
  g clone "$WORK/up.git" "$WORK/other"
}
remote_commit() { echo "$1" >> "$WORK/other/a"; g -C "$WORK/other" commit -am "$1"; g -C "$WORK/other" push origin HEAD:main; g -C "$WORK/repo" fetch; }
local_commit() { echo "$1" >> "$WORK/repo/a"; g -C "$WORK/repo" commit -am "$1"; }

echo "-- the checkout against Git"
fresh
compare "a clean checkout" 0
echo changed >> "$WORK/repo/a"
compare "a tracked file changed" 1
echo more > "$WORK/repo/untracked"
compare "an untracked file is no change" 1
g -C "$WORK/repo" checkout -- a; rm -f "$WORK/repo/untracked"
local_commit l1; local_commit l2
compare "two commits that are not pushed" 1
remote_commit r1
compare "diverged" 1
fresh; remote_commit r1
compare "behind only says nothing" 0
fresh; g -C "$WORK/repo" branch --unset-upstream
local_commit l1
compare "no upstream" 0
fresh; echo changed >> "$WORK/repo/a"; local_commit l1 || true
compare "changed and ahead" 1
fresh; echo changed >> "$WORK/repo/a"; g -C "$WORK/repo" checkout -q --detach
compare "a detached HEAD and a change" 1

echo "-- the running system against the checkout"
fresh
head=$(git -C "$WORK/repo" rev-parse HEAD)
printf 'rev=%s\n' "$head" > "$HS_STATE_DIR/last-rebuild-rev"
compare "built from this revision" 0
printf 'x=1\nrev=fedcba9876543210\nrev=other\n' > "$HS_STATE_DIR/last-rebuild-rev"
compare "built from another revision" 1
printf 'rev=\n' > "$HS_STATE_DIR/last-rebuild-rev"
compare "an empty revision" 0
printf 'revision=abc\n' > "$HS_STATE_DIR/last-rebuild-rev"
compare "a file without a revision" 0
printf 'rev=abc' > "$HS_STATE_DIR/last-rebuild-rev"
compare "a revision without a newline" 1
local_commit l1; remote_commit r1; echo changed >> "$WORK/repo/a"
compare "all three in the order of the script" 3

echo "-- no checkout"
rm -rf "${WORK:?}/repo"
compare "the folder is not there" 0
mkdir "$WORK/repo"
compare "a folder without .git" 0
finish

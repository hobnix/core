#!/usr/bin/env bash
# hs update, hs rebuild and hs system rollback hold the lock over all instances (#1339, ADR 0038 JR26 and JR30): while an instance is
# held they refuse at once, name the job and change nothing; else they hold it for the whole run and it is free afterwards, also after a
# failure and a rollback. Real flock (Linux only); stand-ins for git, sudo, nixos-rebuild and the system. Nothing is built or switched.
# shellcheck disable=SC2016  # the fake programs are text and must stay unexpanded here
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! command -v flock >/dev/null 2>&1 || [ ! -r /proc/self/fdinfo/0 ]; then skip "no flock or no /proc/self/fdinfo (Linux only): instance-lock-update not run"; finish; exit $?; fi

export HS_LANG=en HS_PLAIN=1 HS_CALLER=test HS_ILOCK_DIR=$WORK/run/lock HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin
unset HS_ILOCK_HELD HS_BULK_HELD HS_ILOCK_VIA HS_JOB_UNIT HS_JOB_ID HS_JOB_PID HS_GUIDED_TTY HS_UPDATE_NOTIFY HS_UPDATE_YES HS_NO_ROLLBACK
BIN=$WORK/bin; STATE=$WORK/state; REPO=$WORK/repo; export LOG=$WORK/calls.log SEEN=$WORK/seen.log
mkdir -p "$BIN" "$STATE" "$REPO/scripts"
export HS_STATE_DIR=$STATE HS_REPO=$REPO HS_MACHINE_FILE=$WORK/none.toml HS_CURRENT_SYSTEM=$WORK/current HS_NOTIFY_URL='' HS_LOCKED_MARKER=$WORK/no-lock
export HS_POST_WAIT=0 HS_POST_TRIES=1 HS_HEALTH_WINDOW=0 HS_HEALTH_INTERVAL=0 HS_HEALTH_CHECK=$WORK/health HS_EVENT_NOROOT=1 HS_STATE_DB=$WORK/ev.db
export L=$HS_ILOCK_DIR
printf '#!/usr/bin/env bash\nexit 0\n' > "$WORK/health"

# seen <what>: could another command take an instance now? Written down from inside the run, by every stand-in.
cat > "$BIN/seen" <<'FAKE'
#!/usr/bin/env bash
if [ -e "$L/instance-all" ] && ! flock -n -s "$L/instance-all" true; then echo "$1 held" >> "$SEEN"; else echo "$1 free" >> "$SEEN"; fi
FAKE
export HS_RUN_DIR=$WORK/run
mkdir -p "$HS_RUN_DIR"
cat > "$BIN/nixos-rebuild" <<'FAKE'
#!/usr/bin/env bash
echo "nixos-rebuild $*" >> "$LOG"
# the keep-off block of hs unlock, as each switch finds it
echo "$([ -e "$HS_RUN_DIR/incus-off" ] && echo blocked || echo unblocked)" >> "$LOG.block"
if [ "${2:-}" = --rollback ]; then seen rollback; [ -z "${FAKE_ROLLBACK_FAILS:-}" ]; exit; fi
seen switch
[ -z "${FAKE_WAIT:-}" ] || { : > "$FAKE_WAIT.ready"; for _ in {1..200}; do [ -e "$FAKE_WAIT" ] || break; sleep 0.1; done; }
case "${FAKE_MODE:-ok}" in
  fail) echo "error: build failed"; exit 1 ;;
  half) echo gen-new > "$HS_CURRENT_SYSTEM"; exit 1 ;;
  *) echo gen-new > "$HS_CURRENT_SYSTEM" ;;
esac
FAKE
cat > "$BIN/sudo" <<'FAKE'
#!/usr/bin/env bash
shift 3   # -H -u <owner>
exec "$@"
FAKE
# every git call is written down; the real git does the work
REAL_GIT=$(command -v git); export REAL_GIT
cat > "$BIN/git" <<'FAKE'
#!/usr/bin/env bash
echo "git $*" >> "$LOG"
case " $* " in *" fetch "*) seen fetch ;; esac
exec "$REAL_GIT" "$@"
FAKE
cat > "$BIN/readlink" <<'FAKE'
#!/usr/bin/env bash
if [ "${*: -1}" = "$HS_CURRENT_SYSTEM" ]; then cat "$HS_CURRENT_SYSTEM"; exit 0; fi
PATH=${PATH#*:} exec readlink "$@"
FAKE
printf '#!/usr/bin/env bash\nexit 1\n' > "$BIN/systemctl"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/logger"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/incus"
chmod +x "$BIN"/* "$WORK/health"
export PATH="$BIN:$PATH"

G="$REAL_GIT -c user.name=t -c user.email=t@t -c commit.gpgsign=false"
UP=$WORK/up.git; PUSHER=$WORK/pusher
$REAL_GIT init -q --bare "$UP"; $REAL_GIT clone -q "$UP" "$PUSHER" 2>/dev/null
mkdir -p "$PUSHER/scripts/lib"
# the pulled rebuild.sh is the real one of this tree, so the exec at the end of update.sh is the real hand-over
cp "$SCRIPTS"/rebuild.sh "$PUSHER/scripts/"; cp -r "$SCRIPTS"/lib/. "$PUSHER/scripts/lib/"
( cd "$PUSHER" && $G add -A && $G commit -q -m one && $G push -q origin HEAD 2>/dev/null )
rm -rf "$REPO"; $REAL_GIT clone -q "$UP" "$REPO" 2>/dev/null
echo two > "$PUSHER/f"; ( cd "$PUSHER" && $G add f && $G commit -q -m two && $G push -q origin HEAD 2>/dev/null )

BLOCK=$HS_RUN_DIR/incus-off   # every run starts with it: what must keep it is checked as well as what takes it away
reset() { echo gen-old > "$HS_CURRENT_SYSTEM"; : > "$LOG"; : > "$LOG.block"; : > "$SEEN"; : > "$BLOCK"; unset FAKE_MODE FAKE_WAIT FAKE_ROLLBACK_FAILS; }
switches() { paste -sd'|' "$LOG.block"; }
all_free() { flock -n -x "$L/instance-all" true; }
head_of() { $REAL_GIT -C "$REPO" rev-parse HEAD; }
# run <command...>: sets out and rc; never longer than 60 s
run() { out=$(timeout 60 "$@" </dev/null 2>&1); rc=$?; }
run_yes() { out=$(echo y | HS_GUIDED_TTY=1 timeout 60 "$@" 2>&1); rc=$?; }

UPDATE="bash $SCRIPTS/update.sh"; REBUILD="bash $SCRIPTS/rebuild.sh"; VERBOSE="bash $SCRIPTS/rebuild.sh --verbose"
ROLLBACK="bash $SCRIPTS/system.sh rollback --yes"
BUSY=$HOLDER_BUSY

echo "-- one instance is held: refused at once, the job is named, nothing is changed"
hold_instance
before=$(head_of)
for what in "$UPDATE" "$REBUILD" "$VERBOSE" "$ROLLBACK"; do
  name=${what#bash "$SCRIPTS"/}
  reset; t0=$SECONDS; run $what
  check_eq "$name: exit 1" 1 "$rc"
  check_match "$name: names the job, as one failure line" "✗ $BUSY" "$out"
  check "$name: no machine lines for a person" bash -c '! grep -q "^code" <<<"$1"' _ "$out"
  check "$name: at once" test $((SECONDS - t0)) -le 5
  check_eq "$name: no git and no nixos-rebuild was run" "" "$(cat "$LOG")"
  check_eq "$name: the checkout did not move" "$before" "$(head_of)"
  check "$name: no stamp" test ! -e "$STATE/last-rebuild-rev"
  check "$name: refused, so the block of hs unlock stays" test -e "$BLOCK"
done
reset; run_yes bash "$SCRIPTS/system.sh" rollback
check_match "system rollback at a terminal: refused before the question" "✗ $BUSY" "$out"
check "and nothing was asked" bash -c '! grep -q "previous generation?" <<<"$1"' _ "$out"
check_eq "nothing was run" "" "$(cat "$LOG")"

echo "-- a job gets the refusal lines, so its record has the code"
reset; HS_CALLER=job HS_JOB_ID=x run $REBUILD
check_eq "exit 1" 1 "$rc"
check_match "the code" $'code\tinstance\.busy' "$out"
check_match "the reason" $'reason\t'"$BUSY" "$out"

echo "-- a timer does not wait either; beside a pool change it ends quietly"
reset; t0=$SECONDS; HS_CALLER=timer run $REBUILD
check_eq "refused" 1 "$rc"
check "at once" test $((SECONDS - t0)) -le 5
: > "$HS_LOCK_ADMIN"; reset; HS_CALLER=timer run $REBUILD
check_eq "pool change: exit 0" 0 "$rc"
check_match "and says so" "A pool change is running" "$out"
check_eq "nothing was run" "" "$(cat "$LOG")"
rm -f "$HS_LOCK_ADMIN"
release_instance

echo "-- a recipe holds an instance, also while it waits at a question: refused the same way, and the install is named"
hold_recipe web
for what in "$UPDATE" "$REBUILD" "$VERBOSE" "$ROLLBACK"; do
  name=${what#bash "$SCRIPTS"/}
  reset; run $what
  check_eq "recipe, $name: exit 1" 1 "$rc"
  check_match "recipe, $name: names the install" "$HOLDER_BUSY" "$out"
  check_eq "recipe, $name: no git and no nixos-rebuild was run" "" "$(cat "$LOG")"
done
release_instance

echo "-- free: held for the whole run, released after it"
reset; run $UPDATE
check_eq "update: ok" 0 "$rc"
check_eq "update: held at the fetch and at the switch (through the exec)" "fetch held|switch held" "$(paste -sd'|' "$SEEN")"
check "update: free afterwards" all_free
check "update: it moved the checkout" test "$(head_of)" != "$before"
check_eq "update: the block of hs unlock is gone at the switch, and stays gone" "unblocked gone" "$(switches) $([ -e "$BLOCK" ] && echo there || echo gone)"
check_match "and the run says that Incus may start again" 'hs unlock had left Incus switched off' "$out"
for what in "$REBUILD" "$VERBOSE"; do
  name=${what#bash "$SCRIPTS"/}
  reset; run $what
  check_eq "$name: ok" 0 "$rc"
  check_eq "$name: held at the switch" "switch held" "$(paste -sd'|' "$SEEN")"
  check_eq "$name: no block at the switch" "unblocked" "$(switches)"
  check "$name: free afterwards" all_free
done
reset; rm -f "$BLOCK"; run $REBUILD
check_eq "without a block nothing is said about it" "0 0" "$rc $(grep -c 'left Incus switched off' <<<"$out" || true)"
reset; run $UPDATE
check_match "an update with nothing to rebuild switches nothing" 'no rebuild needed' "$out"
check "so it keeps the block" test -e "$BLOCK"
for flag in --dry-run --help; do
  reset; run bash "$SCRIPTS/rebuild.sh" "$flag"
  check "rebuild.sh $flag switches nothing: it keeps the block" test -e "$BLOCK"
done
reset; : > "$HS_LOCKED_MARKER"; run $REBUILD; rm -f "$HS_LOCKED_MARKER"
check "a rebuild refused for locked storage keeps it" test -e "$BLOCK" -a "$rc" != 0 -a ! -s "$LOG.block"
printf 'bulkType = "snapraid"\n' > "$WORK/bad.toml"; echo zfs > "$WORK/bulk-zfs"
reset; HS_MACHINE_FILE=$WORK/bad.toml HS_BULK_TYPE_FILE=$WORK/bulk-zfs run $REBUILD
check "a rebuild refused by a check before the build keeps it" test -e "$BLOCK" -a "$rc" != 0 -a ! -s "$LOG.block"
reset; out=$(echo n | HS_GUIDED_TTY=1 timeout 60 bash "$SCRIPTS/system.sh" rollback 2>&1); rc=$?
check "a rollback that is not confirmed keeps it" test -e "$BLOCK" -a "$rc" != 0 -a ! -s "$LOG.block"
reset; run $ROLLBACK
check_eq "system rollback --yes: ok" 0 "$rc"
check_eq "system rollback --yes: held at the switch" "rollback held" "$(paste -sd'|' "$SEEN")"
check_eq "system rollback --yes: no block at the switch" "unblocked" "$(switches)"
check "system rollback --yes: free afterwards" all_free
reset; run_yes bash "$SCRIPTS/system.sh" rollback
check_eq "system rollback with the question: held at the switch" "rollback held" "$(paste -sd'|' "$SEEN")"
check_eq "and no block at the switch" "unblocked" "$(switches)"
check "and free afterwards" all_free

echo "-- released after a failure and after a rollback"
for what in "$REBUILD" "$VERBOSE" "$UPDATE --force"; do
  name=${what#bash "$SCRIPTS"/}
  reset; FAKE_MODE=fail run $what
  check "$name: failed" test "$rc" != 0
  check "$name: free after the failure" all_free
done
reset; FAKE_ROLLBACK_FAILS=1 run $ROLLBACK
check "system rollback: failed" test "$rc" != 0
check "system rollback: free after the failure" all_free
reset; HS_UPDATE_NOTIFY=1 FAKE_MODE=half run $REBUILD
check "a switch that broke half way: failed" test "$rc" != 0
check_eq "held through the switch and the rollback" "switch held|rollback held" "$(paste -sd'|' "$SEEN")"
check_eq "neither finds a block, and a failed run puts none back" "unblocked|unblocked gone" "$(switches) $([ -e "$BLOCK" ] && echo there || echo gone)"
check "free after the rollback" all_free
reset; HS_UPDATE_NOTIFY=1 FAKE_MODE=half FAKE_ROLLBACK_FAILS=1 run $REBUILD
check "free when the rollback fails too" all_free

echo "-- while it runs, nothing else takes an instance, and the refusal names the run"
reset; export FAKE_WAIT=$WORK/gate; : > "$FAKE_WAIT"
HS_JOB_UNIT=hs-job-system-update-all-111111 timeout 60 bash "$SCRIPTS/update.sh" --force </dev/null >"$WORK/run.out" 2>&1 &
runner=$!
for _ in {1..300}; do [ ! -e "$FAKE_WAIT.ready" ] || break; sleep 0.1; done
run bash -c '. "$1/lib/ilock.sh"; rc=0; ilock_hold --try db || rc=$?; echo "$rc: $ilock_why"' _ "$SCRIPTS"
check_eq "an instance, asked with --try (the automatic pause): busy, the update is named" \
  "0: 75: all instances are being changed by update.sh (job hs-job-system-update-all-111111); try again when it is done." "$rc: $out"
run $REBUILD
check_match "a second rebuild is refused and names the first run" "being changed by update\.sh \(job hs-job-system-update-all-111111\)" "$out"
rm -f "$FAKE_WAIT"; wait "$runner"; rm -f "$FAKE_WAIT.ready"; unset FAKE_WAIT
check "free again" all_free

echo "-- what stays running after the run does not keep the lock"
# the disks are moved by bulk-mount.sh, whose mergerfs daemons outlive the run. move_bulk_disks looks at fixed paths, so it is cut
# out of rebuild.sh and run beside a stand-in bulk-mount.sh that leaves a process behind.
mkdir -p "$WORK/disks"
printf '#!/usr/bin/env bash\nsleep 20 </dev/null >/dev/null 2>&1 &\necho $! > "%s/daemon.pid"\n' "$WORK" > "$WORK/disks/bulk-mount.sh"
echo snapraid > "$WORK/bulk-type"
fn=$(sed -n '/^move_bulk_disks() {/,/^}/p' "$SCRIPTS/rebuild.sh" | sed "s|/mnt/bulk/data-\*|$WORK/disks/d-*|; s|/var/lib/hs/disks/data-\*|$WORK/disks/d-*|")
mkdir -p "$WORK/disks/d-01"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/mountpoint"; chmod +x "$BIN/mountpoint"
for way in there back; do
  rm -f "$WORK/daemon.pid"
  HS_BULK_TYPE_FILE=$WORK/bulk-type run bash -c 'set -euo pipefail; . "$1/lib/ui.sh"; . "$1/lib/ilock.sh"; eval "$2"; ilock_hold_for_switch; move_bulk_disks "${3/there/}"' \
    "$WORK/disks/mover.sh" "$SCRIPTS" "$fn" "$way"
  check "$way: the daemon runs" kill -0 "$(cat "$WORK/daemon.pid" 2>/dev/null || echo 999999)"
  check "$way: and the lock is free" all_free
  kill "$(cat "$WORK/daemon.pid" 2>/dev/null)" 2>/dev/null || true
done

echo "-- hs docker disable while it backs up: update, rebuild and system rollback are refused until it ends"
if ! command -v jq >/dev/null 2>&1; then skip "jq is not installed: the check with hs docker disable"
else
  cat > "$BIN/docker-incus" <<'FAKE'
#!/usr/bin/env bash
case "$1" in query) echo '{"config":{"user.hs.managed_by":"docker"}}' ;; list) echo RUNNING ;; esac
exit 0
FAKE
  # the backup of the disable: it lasts until the test lets it go
  cat > "$BIN/docker-backup" <<'FAKE'
#!/usr/bin/env bash
[ "$1" != --covers ] || { printf 'covers\tall\n'; exit 0; }
: > "$BACKUP.ready"
for _ in {1..600}; do [ -e "$BACKUP.go" ] && exit 0; sleep 0.1; done
exit 1
FAKE
  printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/docker-manage"
  chmod +x "$BIN/docker-incus" "$BIN/docker-backup" "$BIN/docker-manage"
  export BACKUP=$WORK/backup
  mkdir -p "$WORK/docker-settings"; : > "$WORK/docker-caps"
  reset
  env -u HS_CALLER HS_INCUS="$BIN/docker-incus" HS_DOCKER_BACKUP="$BIN/docker-backup" HS_DOCKER_MANAGE_CT="$BIN/docker-manage" HS_DOCKER_NO_JOB=1 \
    HS_SETTINGS_DIR="$WORK/docker-settings" HS_CAPABILITIES_FILE="$WORK/docker-caps" \
    timeout 60 bash "$SCRIPTS/docker.sh" disable --yes --confirm docker > "$WORK/disable.out" 2>&1 < /dev/null &
  disable_pid=$!
  for _i in {1..200}; do [ ! -e "$BACKUP.ready" ] || break; sleep 0.1; done
  check "the backup of the disable runs" test -e "$BACKUP.ready"
  before=$(head_of)
  for what in "$UPDATE" "$REBUILD" "$ROLLBACK"; do
    name=${what#bash "$SCRIPTS"/}
    reset; run $what
    check_eq "$name: refused during the backup" 1 "$rc"
    check_match "$name: names the disable" "'docker' is being changed by docker\.sh; try again when it is done\." "$out"
    check_eq "$name: no git and no nixos-rebuild was run" "" "$(cat "$LOG")"
    check_eq "$name: the checkout did not move" "$before" "$(head_of)"
  done
  : > "$BACKUP.go"
  rc=0; wait "$disable_pid" || rc=$?
  check_eq "the disable ends well" 0 "$rc"
  check "and all instances are free again" all_free
  reset; run $REBUILD
  check "afterwards a rebuild is no longer refused" bash -c '! grep -q "being changed" <<<"$1"' _ "$out"
fi

echo "-- plans and previews take no lock"
printf '#!/usr/bin/env bash
exit 0
' > "$WORK/preview"
hold_instance
run env HS_UPDATE_PREVIEW="$WORK/preview" bash "$SCRIPTS/system-change.sh" plan rebuild
check_eq "plan rebuild" 0 "$rc"
run env HS_UPDATE_PREVIEW="$WORK/preview" bash "$SCRIPTS/system-change.sh" plan update
check_eq "plan update" 0 "$rc"
run env HS_UPDATE_PREVIEW="$WORK/preview" bash "$SCRIPTS/system-change.sh" plan rollback
check_eq "plan rollback" 0 "$rc"
check_match "the job of the rollback is system.sh, which takes the lock" $'command\tbash .*system\.sh rollback --yes' "$out"
run bash "$SCRIPTS/system.sh" gc 30
check "gc takes no instance lock" bash -c '! grep -q "being changed" <<<"$1"' _ "$out"
release_instance

finish

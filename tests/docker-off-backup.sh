#!/usr/bin/env bash
# hs docker disable with "back it up first": when this request cannot make its own backup, or the backup would not hold all of the
# container docker, nothing is deleted (the real backup.sh, with a fake incus, restic and manage-ct). disable asks for that with
# hs backup now --required and backup.sh --covers docker. Needs jq and flock, no root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_LANG=en HS_PLAIN=1 HS_CALLER=test
unset INVOCATION_ID HS_JOB_ID   # CI runs inside a systemd service: its variable would make every manual call look like a timer

if ! command -v jq >/dev/null 2>&1 || ! command -v flock >/dev/null 2>&1; then skip "jq or flock is not installed"; finish; exit $?; fi

BIN=$WORK/bin; mkdir -p "$BIN"
export MLOG=$WORK/manage.log STATE=$WORK/ct-state RLOG=$WORK/restic.log RFAIL=$WORK/restic-fail
export HS_SETTINGS_DIR=$WORK/settings HS_STATE_DIR=$WORK/state HS_CAPABILITIES_FILE=$WORK/caps HS_DOCKER_NO_JOB=1
export HS_VAULT_DIR=$WORK/vault HS_BACKUP_NO_MOUNT=1 HS_BACKUP_MOUNT=$WORK/mnt HS_BACKUP_CACHE=$WORK/cache
export HS_BULK=$WORK/nobulk HS_FAST=$WORK/nofast HS_ZFS=false HS_JOBS_DIR=$WORK/jobs HS_JOB_RECORD=python HS_JOB_NOBUMP=1
export HS_BACKUP_HOST_FILES=$WORK/host.nix HS_RUN_DIR=$WORK/run HS_DC=dc1 HS_INCUS_ROOT=$WORK/incus
export BLOG=$WORK/backup.log SLOG=$WORK/systemd-run.log CTKIND=$WORK/ct-kind DESELECT=$WORK/deselect SCRIPTS
mkdir -p "$HS_SETTINGS_DIR" "$HS_STATE_DIR/backup-rules" "$HS_VAULT_DIR/secrets" "$HS_BACKUP_MOUNT/restic" "$HS_JOBS_DIR" "$HS_INCUS_ROOT/docker/rootfs/opt/apps"
: > "$HS_CAPABILITIES_FILE"; : > "$HS_BACKUP_MOUNT/restic/config"; : > "$WORK/host.nix"

cat > "$BIN/incus" <<'FAKE'
#!/usr/bin/env bash
case "$1" in
  info) [ "$2" = docker ] && [ -e "$STATE" ]; exit $? ;;
  query) printf '{"type":"%s","status":"Stopped","config":{"user.hs.managed_by":"docker"},"expanded_devices":{}}\n' "$(cat "$CTKIND" 2>/dev/null || echo container)" ;;
esac
exit 0
FAKE
cat > "$BIN/restic" <<'FAKE'
#!/usr/bin/env bash
echo "restic $*" >> "$RLOG"
case " $* " in *" backup "*)
  [ ! -e "$RFAIL" ] || exit 3
  [ ! -e "$DESELECT" ] || : > "$HS_STATE_DIR/backup-instances" ;;   # someone switches docker off while the backup runs
esac
exit 0
FAKE
# stands in for backup.sh where a test wants to see the call and its HS_JOB_ID; it runs the real one
cat > "$BIN/backup-seen" <<'FAKE'
#!/usr/bin/env bash
echo "backup $* job=${HS_JOB_ID-unset}" >> "$BLOG"
exec bash "$SCRIPTS/backup.sh" "$@"
FAKE
printf '#!/usr/bin/env bash\necho "backup $*" >> "$BLOG"\n' > "$BIN/backup-mute"   # answers nothing and exits 0
printf '#!/usr/bin/env bash\necho "$*" >> "$SLOG"\n' > "$BIN/systemd-run"
cat > "$BIN/manage" <<'FAKE'
#!/usr/bin/env bash
echo "manage-ct $*" >> "$MLOG"
case "$*" in *--delete*) rm -f "$STATE" ;; esac
exit 0
FAKE
chmod +x "$BIN/incus" "$BIN/restic" "$BIN/manage" "$BIN/backup-seen" "$BIN/backup-mute" "$BIN/systemd-run"
export PATH="$BIN:$PATH" HS_DOCKER_MANAGE_CT=$BIN/manage HS_INCUS=$BIN/incus
unset HS_DOCKER_BACKUP
B="bash $SCRIPTS/backup.sh"
D="bash $SCRIPTS/docker.sh"
J="python3 $SCRIPTS/job-record.py"
reset() {
  : > "$STATE"; echo webui > "$HS_SETTINGS_DIR/dockerManager"; : > "$MLOG"; : > "$RLOG"
  rm -f "$RFAIL" "$HS_STATE_DIR/restic-password" "$HS_STATE_DIR/vault-uuid" "$HS_STATE_DIR/backup.state"
  rm -f "$HS_STATE_DIR/backup-rules/docker" "$CTKIND" "$DESELECT"; : > "$BLOG"; : > "$SLOG"
  echo pw > "$HS_STATE_DIR/restic-password"; echo docker > "$HS_STATE_DIR/backup-instances"
}
unselect() { : > "$HS_STATE_DIR/backup-instances"; }
rules() { printf '%s\n' "$@" > "$HS_STATE_DIR/backup-rules/docker"; }
covers() { $B --covers docker 2>&1; }
no_restic() { check_eq "$1: no backup was started" 0 "$(grep -c . "$RLOG" || true)"; }
disable() { rc=0; out=$($D disable --yes --confirm docker </dev/null 2>&1) || rc=$?; }
deleted() { grep -qF -- '--delete' "$MLOG"; }
refused() {   # refused "what" regex: disable failed, nothing was deleted, the output says why
  [ "$rc" -ne 0 ] && pass "$1: exit not 0" || fail "$1: disable ended 0 ($out)"
  ! deleted && [ -e "$STATE" ] && pass "$1: nothing deleted" || fail "$1: docker was deleted"
  check_match "$1: says why" "$2" "$out"
  check_match "$1: says nothing was deleted" "Nothing was deleted" "$out"
}
new_job() {   # a running job record, as the parent job of hs docker disable has one
  jid=$($J new --slug docker-disable --desc "hs docker disable" --unit hs-job-docker-disable-1 --source cli)
  $J run "$jid" >/dev/null 2>&1
}
job_state() { $J get "$jid" 2>/dev/null | jq -r .state; }

# the lock backup.sh takes: /run when it is writable (root), else in the state folder
lock=/run/hs-backup.lock
[ -w /run ] || lock=$HS_STATE_DIR/.backup.lock
hold() { exec 8>"$lock"; flock -n 8; }
release() { exec 8>&-; }

echo "-- a free lock: disable makes its backup, then deletes"
reset; disable
check_eq "exit 0" 0 "$rc"
grep -q ' backup ' "$RLOG" && pass "restic ran" || fail "no backup: $out"
deleted && pass "then deleted" || fail "not deleted: $out"

if ! hold; then skip "another backup of this machine holds the lock"; finish; exit $?; fi

echo "-- another backup holds the lock"
reset; disable
refused "held lock" "Another backup is running"
check_eq "held lock: restic did not run" 0 "$(grep -c . "$RLOG" || true)"

echo "-- the same inside a background job (HS_JOB_ID)"
reset; new_job
rc=0; out=$(HS_JOB_ID=$jid HS_CALLER=job $D disable --yes --confirm docker </dev/null 2>&1) || rc=$?
refused "job, held lock" "Another backup is running"
check_eq "job, held lock: the parent job is not marked skipped" running "$(job_state)"

echo "-- scheduled and plain second starts still skip quietly"
for how in --scheduled -; do
  reset; args=(); [ "$how" = - ] || args=("$how")
  rc=0; out=$($B now ${args[@]+"${args[@]}"} 2>&1) || rc=$?
  check_eq "now $how: exit 0" 0 "$rc"
  check_match "now $how: says so" "Already running" "$out"
  new_job
  rc=0; HS_JOB_ID=$jid HS_CALLER=job $B now ${args[@]+"${args[@]}"} >/dev/null 2>&1 || rc=$?
  check_eq "now $how as a job: exit 0" 0 "$rc"
  check_eq "now $how as a job: ends skipped" skipped "$(job_state)"
done
release

echo "-- the vault is closed"
if ln -s "$WORK/nowhere" "$WORK/probe" 2>/dev/null && [ -L "$WORK/probe" ]; then
  for caller in test job timer; do
    reset; rm -f "$HS_STATE_DIR/restic-password"
    echo uuid > "$HS_STATE_DIR/vault-uuid"; ln -s "$HS_VAULT_DIR/secrets/restic-password" "$HS_STATE_DIR/restic-password"
    rc=0; out=$(HS_CALLER=$caller $D disable --yes --confirm docker </dev/null 2>&1) || rc=$?
    refused "closed vault ($caller)" "vault is closed"
  done
  # without HS_JOB_ID and without a terminal, as a systemd unit (the web interface): disable passes no job id to the backup
  reset; rm -f "$HS_STATE_DIR/restic-password"
  echo uuid > "$HS_STATE_DIR/vault-uuid"; ln -s "$HS_VAULT_DIR/secrets/restic-password" "$HS_STATE_DIR/restic-password"
  rc=0; out=$(INVOCATION_ID=x $D disable --yes --confirm docker </dev/null 2>&1) || rc=$?
  refused "closed vault (unit without a terminal)" "vault is closed"
  rc=0; INVOCATION_ID=x $B now --required </dev/null >/dev/null 2>&1 || rc=$?
  check_eq "now --required in a unit without a job: exit 1" 1 "$rc"
  rc=0; HS_CALLER=job $B now >/dev/null 2>&1 || rc=$?
  check_eq "a plain job still skips a closed vault with exit 0" 0 "$rc"
  rc=0; $B now --scheduled >/dev/null 2>&1 || rc=$?
  check_eq "the nightly run still skips a closed vault with exit 0" 0 "$rc"
else skip "no symbolic links on this file system (closed vault)"; fi

echo "-- the backup is not set up"
reset; rm -f "$HS_STATE_DIR/restic-password"; disable
refused "not set up" "Not set up yet"

echo "-- no repository on the disk"
reset; rm -f "$HS_BACKUP_MOUNT/restic/config"; disable
refused "no repository" "No backup repository"
: > "$HS_BACKUP_MOUNT/restic/config"

echo "-- the backup disk is missing"
reset
rc=0; out=$(HS_BACKUP_NO_MOUNT='' HS_BACKUP_MOUNT=$WORK/not-mounted HS_BACKUP_DEV=$WORK/no-disk $D disable --yes --confirm docker </dev/null 2>&1) || rc=$?
refused "no disk" "Backup disk not found"

echo "-- a backup with a failed part"
reset; : > "$RFAIL"; disable
refused "failed part" "Backup finished with errors"

echo "-- --required"
reset
rc=0; out=$($B now --required --dry-run 2>&1) || rc=$?
check_eq "with --dry-run: refused (it makes no backup)" 1 "$rc"
rc=0; $B now --required --scheduled >/dev/null 2>&1 || rc=$?
check_eq "with --scheduled: refused" 1 "$rc"
rc=0; $B now --scheduled --required >/dev/null 2>&1 || rc=$?
check_eq "after --scheduled: refused" 1 "$rc"
rc=0; $B report --required >/dev/null 2>&1 || rc=$?
check_eq "only now takes it" 1 "$rc"
check_eq "none of them ran restic" 0 "$(grep -c . "$RLOG" || true)"

echo "-- the backup of disable does not report into the caller's job"
reset; new_job
rc=0; HS_JOB_ID=$jid HS_CALLER=job HS_DOCKER_BACKUP=$BIN/backup-seen $D disable --yes --confirm docker </dev/null >/dev/null 2>&1 || rc=$?
check_eq "job: exit 0" 0 "$rc"
check_match "backup now gets an empty HS_JOB_ID" '^backup now --required job=$' "$(grep ' now ' "$BLOG" || true)"

echo "-- backup.sh --covers"
reset; check_eq "selected, no rules: all" $'covers\tall' "$(covers)"
reset; unselect
check_eq "not selected: none, with the fix" $'covers\tnone\nfix\ths backup ct docker on' "$(covers)"
reset; rules 'include /opt/apps' 'exclude *.log'
check_eq "include rules: part" $'covers\tpart\ninclude\t/opt/apps\nexclude\t*.log\nfix\ths backup ct docker reset' "$(covers)"
reset; unselect; rules 'include /opt/apps'
check_eq "not selected and include rules: both fixes" $'covers\tnone\ninclude\t/opt/apps\nfix\ths backup ct docker on\nfix\ths backup ct docker reset' "$(covers)"
reset; rules 'exclude *.log'
check_eq "excludes without an include do nothing in the backup: all" $'covers\tall' "$(covers)"
reset; rules 'include /opt/apps'; echo virtual-machine > "$CTKIND"
check_eq "a virtual machine is exported whole, rules or not: all" $'covers\tall' "$(covers)"

echo "-- docker is not in the backup"
reset; unselect; disable
refused "not selected" "not in the backup"
check_match "not selected: how to include it" "hs backup ct docker on" "$out"
check_match "not selected: the way without a backup" "hs docker disable --no-backup" "$out"
no_restic "not selected"

echo "-- only parts of docker are in the backup"
reset; rules 'include /opt/apps' 'exclude *.log'; disable
refused "include rules" "only parts of docker"
check_match "include rules: names what is in" "/opt/apps" "$out"
check_match "include rules: names the exclude" '\*\.log' "$out"
check_match "include rules: how to include all" "hs backup ct docker reset" "$out"
check_match "include rules: the way without a backup" "hs docker disable --no-backup" "$out"
no_restic "include rules"

echo "-- an answer that is not 'all' counts as not complete"
reset
rc=0; out=$(HS_DOCKER_BACKUP=$BIN/backup-mute $D disable --yes --confirm docker </dev/null 2>&1) || rc=$?
refused "no answer" "Could not find out"
check_eq "no answer: no backup was asked for" 0 "$(grep -c ' now' "$BLOG" || true)"

echo "-- the selection changes while the backup runs"
reset; : > "$DESELECT"; disable
refused "changed during the backup" "not in the backup"

echo "-- --no-backup is not affected"
reset; unselect; rules 'include /opt/apps'
rc=0; out=$($D disable --yes --confirm docker --no-backup </dev/null 2>&1) || rc=$?
check_eq "exit 0" 0 "$rc"
deleted && pass "deleted" || fail "not deleted: $out"

echo "-- in a terminal"
if command -v script >/dev/null 2>&1; then
  T="env -u HS_CALLER $D disable"   # a person at a terminal: no HS_CALLER
  reset; unselect
  out=$(printf 'y\ndocker\n' | timeout 60 script -qec "$T" /dev/null 2>&1) || true
  ! deleted && pass "terminal, backup wanted: nothing deleted" || fail "terminal: docker was deleted ($out)"
  check_match "terminal: how to include it" "hs backup ct docker on" "$out"
  reset
  out=$(printf 'y\ndocker\n' | timeout 60 script -qec "$T" /dev/null 2>&1) || true
  deleted && pass "terminal, all of docker in the backup: deleted" || fail "terminal: not deleted ($out)"
  reset; unselect
  out=$(printf 'n\ndocker\n' | timeout 60 script -qec "$T" /dev/null 2>&1) || true
  deleted && pass "terminal, backup declined: deleted" || fail "terminal, declined: not deleted ($out)"
else skip "script is not installed (terminal)"; fi

echo "-- --job: the starter refuses, and the job checks again"
unset HS_DOCKER_NO_JOB
reset; unselect
rc=0; out=$($D disable --yes --confirm docker --job </dev/null 2>&1) || rc=$?
refused "--job, not selected" "not in the backup"
check_eq "no job was started" 0 "$(grep -c . "$SLOG" || true)"
reset
rc=0; out=$($D disable --yes --confirm docker --job </dev/null 2>&1) || rc=$?
check_eq "--job: exit 0" 0 "$rc"
! deleted && pass "the starter deletes nothing" || fail "the starter deleted"
no_restic "the starter"
check_match "the job is asked for the backup" 'docker\.sh disable --yes --confirm docker$' "$(cat "$SLOG")"
unselect; new_job
rc=0; out=$(HS_JOB_ID=$jid HS_CALLER=job $D disable --yes --confirm docker </dev/null 2>&1) || rc=$?
refused "the job, docker switched off since" "not in the backup"
no_restic "the job, docker switched off since"
reset; new_job
rc=0; out=$(HS_JOB_ID=$jid HS_CALLER=job $D disable --yes --confirm docker </dev/null 2>&1) || rc=$?
check_eq "the job: exit 0" 0 "$rc"
grep -q ' backup ' "$RLOG" && deleted && pass "the job backs up, then deletes" || fail "the job: $out"
if hold; then
  reset; new_job
  rc=0; out=$(HS_JOB_ID=$jid HS_CALLER=job $D disable --yes --confirm docker </dev/null 2>&1) || rc=$?
  refused "the job, another backup runs" "Another backup is running"
  check_eq "the job is not marked skipped" running "$(job_state)"
  release
fi
reset; unselect
rc=0; out=$($D disable --yes --confirm docker --no-backup --job </dev/null 2>&1) || rc=$?
check_eq "--job --no-backup: exit 0" 0 "$rc"
check_match "--no-backup is handed to the job" 'docker\.sh disable --yes --confirm docker --no-backup$' "$(cat "$SLOG")"

finish

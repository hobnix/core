#!/usr/bin/env bash
# hs docker disable with "back it up first": when this request cannot make its own backup, nothing is deleted (the real backup.sh,
# with a fake incus, restic and manage-ct). hs backup now --required is how disable asks for that. Needs jq and flock, no root.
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
export HS_BACKUP_HOST_FILES=$WORK/host.nix HS_RUN_DIR=$WORK/run HS_DC=dc1
mkdir -p "$HS_SETTINGS_DIR" "$HS_STATE_DIR" "$HS_VAULT_DIR/secrets" "$HS_BACKUP_MOUNT/restic" "$HS_JOBS_DIR"
: > "$HS_CAPABILITIES_FILE"; : > "$HS_BACKUP_MOUNT/restic/config"; : > "$WORK/host.nix"

cat > "$BIN/incus" <<'FAKE'
#!/usr/bin/env bash
case "$1" in
  info) [ "$2" = docker ] && [ -e "$STATE" ]; exit $? ;;
  query) echo '{"type":"container","config":{"user.hs.managed_by":"docker"},"expanded_devices":{}}' ;;
esac
exit 0
FAKE
cat > "$BIN/restic" <<'FAKE'
#!/usr/bin/env bash
echo "restic $*" >> "$RLOG"
case " $* " in *" backup "*) [ ! -e "$RFAIL" ] || exit 3 ;; esac
exit 0
FAKE
cat > "$BIN/manage" <<'FAKE'
#!/usr/bin/env bash
echo "manage-ct $*" >> "$MLOG"
case "$*" in *--delete*) rm -f "$STATE" ;; esac
exit 0
FAKE
chmod +x "$BIN/incus" "$BIN/restic" "$BIN/manage"
export PATH="$BIN:$PATH" HS_DOCKER_MANAGE_CT=$BIN/manage HS_INCUS=$BIN/incus
unset HS_DOCKER_BACKUP
B="bash $SCRIPTS/backup.sh"
D="bash $SCRIPTS/docker.sh"
J="python3 $SCRIPTS/job-record.py"
reset() {
  : > "$STATE"; echo webui > "$HS_SETTINGS_DIR/dockerManager"; : > "$MLOG"; : > "$RLOG"
  rm -f "$RFAIL" "$HS_STATE_DIR/restic-password" "$HS_STATE_DIR/vault-uuid" "$HS_STATE_DIR/backup.state"
  echo pw > "$HS_STATE_DIR/restic-password"
}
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

finish

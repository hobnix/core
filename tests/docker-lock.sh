#!/usr/bin/env bash
# The instance lock of hs docker (enable, disable, mount, gpu) and hs remote (attach, detach), #1339: each command is refused while another
# command holds the instance, names it and changes nothing; a dry run needs no lock; every change runs while the lock is held; a caller that
# holds the instance passes it on. Real processes and real flock: needs Linux. No root, no Incus (fakes).
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_LANG=en HS_PLAIN=1
unset HS_CALLER HS_ILOCK_HELD HS_BULK_HELD HS_JOB_ID HS_JOB_UNIT

if ! command -v flock >/dev/null 2>&1 || [ ! -r /proc/self/fdinfo/0 ]; then skip "no flock or no /proc/self/fdinfo (Linux only): docker-lock not run"; finish; exit $?; fi
if ! command -v jq >/dev/null 2>&1; then skip "jq is not installed: docker-lock not run"; finish; exit $?; fi

BIN=$WORK/bin; mkdir -p "$BIN"
export HS_ILOCK_DIR=$WORK/run/lock HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_BULK_PAUSE=$WORK/bulk.paused
export HS_SETTINGS_DIR=$WORK/settings HS_STATE_DIR=$WORK/state HS_CAPABILITIES_FILE=$WORK/caps HS_DOCKER_NO_JOB=1
export HS_BULK=$WORK/nobulk HS_FAST=$WORK/nofast HS_ZFS=false HS_REMOTE_ROOT=$WORK/mnt HS_MOUNTPOINT=true
export CHANGES=$WORK/changes.log STATE=$WORK/ct-state OWNERF=$WORK/ct-owner GPUDEV=$WORK/gpu-dev RDEV=$WORK/remote-dev
mkdir -p "$HS_SETTINGS_DIR" "$HS_STATE_DIR"

# changed <instance> <what>: one line per change, with whether the instance was locked at that moment (a new open of the file conflicts)
cat > "$BIN/changed" <<'FAKE'
#!/usr/bin/env bash
f=$HS_ILOCK_DIR/instance/$1; shift
a=$HS_ILOCK_DIR/instance-all
if { [ -e "$f" ] && ! flock -n -x "$f" true; } || { [ -e "$a" ] && ! flock -n -s "$a" true; }; then echo "held $*" >> "$CHANGES"; else echo "free $*" >> "$CHANGES"; fi
FAKE
fake_incus "$BIN/incus" <<'FAKE'
case "$1" in
  info) [ "$2" != docker ] || { [ -e "$STATE" ]; exit $?; } ;;
  query) case "$2" in
      /1.0/resources) echo '{"gpu":{"cards":[{"driver":"i915","pci_address":"0000:00:02.0","product":"UHD"}]}}' ;;
      /1.0/instances/docker) jq -n --arg o "$(cat "$OWNERF" 2>/dev/null || true)" '{config:(if $o=="" then {} else {"user.hs.managed_by":$o} end)}' ;;
      *) echo '{"config":{}}' ;;
    esac ;;
  list) case "$*" in *" s"*) echo RUNNING ;; *) echo '"10.0.0.5 (eth0)"' ;; esac ;;
  config)
    if [ "$2" = get ] || [ "$2" = show ]; then exit 0; fi
    if [ "$2" = device ] && [ "$3" = get ]; then
      case "$5" in gpu) [ -e "$GPUDEV" ] || exit 1 ;; remote-*) [ -e "$RDEV" ] || exit 1 ;; *) exit 1 ;; esac
      echo x; exit 0
    fi
    if [ "$2" = device ]; then changed "$4" "incus $*"; else changed "$3" "incus $*"; fi
    [ "$2" != set ] || echo "${4#user.hs.managed_by=}" > "$OWNERF" ;;
  exec) case "$*" in *"getent group render"*) echo "render:x:993:" ;; *"cat /root/hs-dc-backup"*) echo domain-backup ;; esac ;;
esac
exit 0
FAKE
cat > "$BIN/manage" <<'FAKE'
#!/usr/bin/env bash
case "$*" in *--snapshots*) exit 0 ;; esac
changed docker "manage-ct $*"
case "$*" in *--create*) : > "$STATE" ;; *--delete*) rm -f "$STATE" "$OWNERF" ;; esac
exit 0
FAKE
# the backup: it records HS_JOB_ID, and takes docker and another instance itself, as a stage of it could (nested under the hold of disable)
cat > "$BIN/backup" <<'FAKE'
#!/usr/bin/env bash
[ "$1" != --covers ] || { printf 'covers\tall\n'; exit 0; }   # a question, it changes nothing
changed docker "backup $*"
echo "job=${HS_JOB_ID:-}" >> "$CHANGES.job"
for i in docker web; do bash "$SCRIPTS/lib/ilock.sh" run "$i" -- true || exit 1; done
FAKE
for n in mkshare snaps; do
  printf '#!/usr/bin/env bash\nchanged docker "%s $*"\n' "$n" > "$BIN/$n"
done
# hs remote wants root; a person (no HS_CALLER) must be able to be one here
printf '#!/usr/bin/env bash\n[ "$*" = -u ] && { echo 0; exit 0; }\nexec /usr/bin/id "$@"\n' > "$BIN/id"
chmod +x "$BIN"/*
export SCRIPTS PATH="$BIN:$PATH" HS_INCUS=$BIN/incus HS_DOCKER_MANAGE_CT=$BIN/manage HS_DOCKER_BACKUP=$BIN/backup HS_DOCKER_CREATE_SHARE=$BIN/mkshare HS_DOCKER_SNAPS=$BIN/snaps

D="bash $SCRIPTS/docker.sh"
R="bash $SCRIPTS/remote.sh"
ILOCK="bash $SCRIPTS/lib/ilock.sh"
printf 'nas\tnas.lan\tfilms\tu\t\t-\n' > "$HS_STATE_DIR/remote-mounts"

cat > "$WORK/other-change.sh" <<'X'
: > "$1"
while [ ! -e "$2" ]; do sleep 0.1; done
X
HOLDER=""
hold() {   # hold <instance>: another command that holds it until let_go
  rm -f "$WORK/ready" "$WORK/go"
  $ILOCK run "$1" -- bash "$WORK/other-change.sh" "$WORK/ready" "$WORK/go" & HOLDER=$!
  timeout 10 bash -c 'while [ ! -e "$1" ]; do sleep 0.1; done' _ "$WORK/ready" || fail "the holder of $1 did not start"
}
let_go() { : > "$WORK/go"; wait "$HOLDER" 2>/dev/null; HOLDER=""; }

# the state a command starts from
off() { rm -f "$STATE" "$OWNERF" "$GPUDEV" "$RDEV" "$HS_SETTINGS_DIR"/*; : > "$HS_CAPABILITIES_FILE"; : > "$CHANGES"; }
on() { off; : > "$STATE"; echo docker > "$OWNERF"; echo docker > "$HS_CAPABILITIES_FILE"; }
on_gpu() { on; echo 0000:00:02.0 > "$GPUDEV"; }
plain() { off; }
attached() { off; : > "$RDEV"; }

# excluded <title> <state> <instance> <change expected> <command...>
excluded() {
  local title=$1 state=$2 inst=$3 want=$4 out rc before
  shift 4
  echo "-- $title"
  $state; before=$(cat "$HS_SETTINGS_DIR"/* "$HS_CAPABILITIES_FILE" 2>/dev/null)
  hold "$inst"
  rc=0; out=$("$@" 2>&1 </dev/null) || rc=$?
  [ "$rc" -ne 0 ] && pass "refused while held" || fail "$title: not refused: $out"
  grep -q "'$inst' is being changed by other-change.sh" <<<"$out" && pass "names the holder" || fail "$title: holder: $out"
  grep -q "^status" <<<"$out" && fail "$title: a person got machine lines: $out" || pass "a person gets the failure line"
  check_eq "nothing changed" "" "$(cat "$CHANGES")"
  check_eq "settings untouched" "$before" "$(cat "$HS_SETTINGS_DIR"/* "$HS_CAPABILITIES_FILE" 2>/dev/null)"
  rc=0; out=$(HS_CALLER=web "$@" 2>&1 </dev/null) || rc=$?
  [ "$rc" -ne 0 ] && grep -qx $'code\tinstance.busy' <<<"$out" && grep -qx $'status\trefused' <<<"$out" &&
    pass "the interface gets the coded refusal" || fail "$title: machine refusal (rc $rc): $out"
  check_eq "nothing changed for the interface" "" "$(cat "$CHANGES")"
  let_go
  $state
  rc=0; out=$("$@" 2>&1 </dev/null) || rc=$?
  check_eq "runs when free" 0 "$rc"
  grep -qF -- "$want" "$CHANGES" && pass "made its change" || fail "$title: change missing: $(cat "$CHANGES") $out"
  grep -v "^held " "$CHANGES" | grep -q . && fail "$title: a change without the lock: $(cat "$CHANGES")" || pass "every change ran under the lock"
  flock -n -x "$HS_ILOCK_DIR/instance/$inst" true && pass "free again afterwards" || fail "$title: the lock stayed"
}

# unlocked <title> <state> <command...>: runs while docker is held and changes nothing
unlocked() {
  local title=$1 state=$2 out rc
  shift 2
  $state; hold docker
  rc=0; out=$("$@" 2>&1 </dev/null) || rc=$?
  [ "$rc" = 0 ] && [ ! -s "$CHANGES" ] && pass "$title takes no lock" || fail "$title (rc $rc): $out $(cat "$CHANGES")"
  let_go
}

excluded "enable" off docker "incus config set docker user.hs.managed_by=docker" $D enable --yes
excluded "enable, Docker on already: the share apps" on docker "manage-ct docker --add-storage shares apps" $D enable --yes
excluded "disable" on docker "manage-ct docker --delete --yes" $D disable --yes --confirm docker --no-backup
excluded "disable with its backup: locked before it" on docker "backup now" $D disable --yes --confirm docker
excluded "mount a share" on docker "manage-ct docker --add-storage shares media /media --as 1001:1001" $D mount media /media --as 1001:1001 --yes
excluded "mount a remote share" on docker "incus config device add docker remote-nas" $D mount remote:nas /media --yes
excluded "gpu on" on docker "incus config device add docker gpu" $D gpu on --yes
excluded "gpu off" on_gpu docker "incus config device remove docker gpu" $D gpu off --yes
excluded "remote attach" plain web "incus config device add web remote-nas" $R attach nas web
excluded "remote detach" attached web "incus config device remove web remote-nas" $R detach nas web

# excluded_by_recipe <title> <state> <instance> <command...>: the holder is a recipe that waits at a question
excluded_by_recipe() {
  local title=$1 state=$2 inst=$3 out rc
  shift 3
  echo "-- a recipe holds $inst: $title"
  $state; hold_recipe "$inst"
  rc=0; out=$("$@" 2>&1 </dev/null) || rc=$?
  check_eq "$title, a recipe holds: refused" 1 "$rc"
  check_match "$title, a recipe holds: names the install" "$HOLDER_BUSY" "$out"
  check_eq "$title, a recipe holds: nothing changed" "" "$(cat "$CHANGES")"
  release_instance
}
excluded_by_recipe "enable" off docker $D enable --yes
excluded_by_recipe "enable, Docker on already" on docker $D enable --yes
excluded_by_recipe "disable" on docker $D disable --yes --confirm docker --no-backup
excluded_by_recipe "disable with its backup" on docker $D disable --yes --confirm docker
excluded_by_recipe "mount a share" on docker $D mount media /media --as 1001:1001 --yes
excluded_by_recipe "mount a remote share" on docker $D mount remote:nas /media --yes
excluded_by_recipe "gpu on" on docker $D gpu on --yes
excluded_by_recipe "gpu off" on_gpu docker $D gpu off --yes
excluded_by_recipe "enable as a job" off docker env -u HS_DOCKER_NO_JOB HS_JOBS_DIR="$WORK/jobs" $D enable --yes --job
excluded_by_recipe "mount as a job" on docker env -u HS_DOCKER_NO_JOB HS_JOBS_DIR="$WORK/jobs" $D mount media /media --as 1001:1001 --yes --job
excluded_by_recipe "remote attach" plain web $R attach nas web
excluded_by_recipe "remote detach" attached web $R detach nas web

echo "-- remote attach makes no folder when it is refused"
off; rm -rf "$HS_REMOTE_ROOT"; hold web
$R attach nas web >/dev/null 2>&1
[ ! -e "$HS_REMOTE_ROOT/nas" ] && pass "no folder" || fail "the folder was made before the refusal"
let_go

echo "-- dry runs and migrate"
unlocked "enable --dry-run" off $D enable --dry-run
unlocked "disable --dry-run" on $D disable --dry-run
unlocked "mount --dry-run" on $D mount media /media --as 1001:1001 --dry-run
unlocked "gpu on --dry-run" on $D gpu on --dry-run
unlocked "gpu off --dry-run" on_gpu $D gpu off --dry-run
unlocked "migrate" on $D migrate

echo "-- a caller that holds the instance passes it on; one that holds another takes docker too"
on
rc=0; out=$($ILOCK run docker -- $D mount media /media --as 1001:1001 --yes 2>&1 </dev/null) || rc=$?
check_eq "caller holds docker" 0 "$rc"
on
rc=0; out=$($ILOCK run films -- $D mount media /media --as 1001:1001 --yes 2>&1 </dev/null) || rc=$?
check_eq "caller holds another instance, docker free" 0 "$rc"
on; hold docker
rc=0; out=$($ILOCK run films -- $D mount media /media --as 1001:1001 --yes 2>&1 </dev/null) || rc=$?
[ "$rc" -ne 0 ] && grep -q "may not wait" <<<"$out" && [ ! -s "$CHANGES" ] && pass "a late take of a busy docker is refused" || fail "late (rc $rc): $out"
let_go

echo "-- disable with the real hs backup now under the hold"
on; mkdir -p "$WORK/mnt-backup/restic"; echo x > "$WORK/mnt-backup/restic/config"; echo pw > "$HS_STATE_DIR/restic-password"
printf '#!/usr/bin/env bash\nchanged docker "restic $*"\n' > "$BIN/restic"; chmod +x "$BIN/restic"
# a stub hobnix for the volumes step of that backup (its own test is tests/backup-volumes-rust.sh), for this call only
printf '#!/bin/sh\ncase "$2" in run) printf "none\\nsummary\\t0\\t0\\t0\\n" ;; esac\nexit 0\n' > "$WORK/hobnix-stub"; chmod +x "$WORK/hobnix-stub"
echo docker > "$HS_STATE_DIR/backup-instances"; mkdir -p "$WORK/incus-root/docker/rootfs"   # all of docker is in the backup
rc=0; out=$(env -u HS_DOCKER_BACKUP HOBNIX_BIN="$WORK/hobnix-stub" HS_INCUS_ROOT="$WORK/incus-root" HS_BACKUP_NO_MOUNT=1 HS_BACKUP_MOUNT="$WORK/mnt-backup" HS_BACKUP_CACHE="$WORK/cache" HS_RUN_DIR="$WORK/run" \
  HS_STATE_DB="$WORK/ev.db" HS_EVENT_NOROOT=1 HS_BACKUP_NOTIFY=true $D disable --yes --confirm docker 2>&1 </dev/null) || rc=$?
check_eq "the real backup is not refused" 0 "$rc"
[ "$rc" = 0 ] || printf '%s\n' "$out" | tail -20
grep -q "^held restic .*backup " "$CHANGES" && grep -q "^held manage-ct docker --delete" "$CHANGES" && ! grep -q "^free " "$CHANGES" &&
  pass "backup and delete ran under the lock" || fail "changes: $(cat "$CHANGES")"
flock -n -x "$HS_ILOCK_DIR/instance/docker" true && flock -n -x "$HS_ILOCK_DIR/instance-all" true &&
  pass "nothing keeps a lock afterwards" || fail "a lock stayed"

echo "-- disable --job: the starting command only checks, the job takes the lock and backs up under it"
export JOBARGS=$WORK/job-args
printf '#!/usr/bin/env bash\nprintf "%%s\\n" "$@" > "$JOBARGS"\n' > "$BIN/systemd-run"; chmod +x "$BIN/systemd-run"
starter() { env -u HS_DOCKER_NO_JOB HS_JOBS_DIR="$WORK/jobs" $D disable --yes --confirm docker --job "$@" 2>&1 </dev/null; }
job_args() { awk 'seen { print } /\/docker\.sh$/ { seen = 1 }' "$JOBARGS"; }
on; rm -f "$JOBARGS"; hold docker
rc=0; out=$(starter) || rc=$?
[ "$rc" -ne 0 ] && grep -q "'docker' is being changed by other-change.sh" <<<"$out" && pass "refused while held" || fail "job, held (rc $rc): $out"
check_eq "held: no backup, nothing changed" "" "$(cat "$CHANGES")"
[ ! -e "$JOBARGS" ] && pass "held: no job is started" || fail "a job was started"
let_go
on; rm -f "$JOBARGS" "$CHANGES.job"
rc=0; out=$(starter) || rc=$?
check_eq "the starting command ends well" 0 "$rc"
check_eq "it changes nothing and makes no backup" "" "$(cat "$CHANGES")"
flock -n -x "$HS_ILOCK_DIR/instance/docker" true && pass "free when it has ended" || fail "the starter kept the lock"
check_eq "the job backs up itself" "disable --yes --confirm docker" "$(job_args | paste -sd' ')"
mapfile -t jargs < <(job_args)
rc=0; out=$(HS_CALLER=job HS_JOB_ID=job-1 HS_JOBS_DIR="$WORK/jobs" $D "${jargs[@]}" 2>&1 </dev/null) || rc=$?
check_eq "the job ends well" 0 "$rc"
check_eq "backup, then delete, both under the lock" "held backup now --required --whole docker,held manage-ct docker --delete --yes" "$(paste -sd, "$CHANGES")"
check_eq "the backup does not report into the record of this job" "job=" "$(cat "$CHANGES.job")"
on; rm -f "$JOBARGS"
starter --no-backup >/dev/null
check_eq "--no-backup is handed to the job" "disable --yes --confirm docker --no-backup" "$(job_args | paste -sd' ')"
on; hold docker
rc=0; out=$(HS_CALLER=job $D disable --yes --confirm docker 2>&1 </dev/null) || rc=$?
[ "$rc" -ne 0 ] && [ ! -s "$CHANGES" ] && pass "a job that finds docker held ends before the backup" || fail "job (rc $rc): $(cat "$CHANGES") $out"
let_go

cat > "$WORK/switch.sh" <<'X'
. "$SCRIPTS/lib/ui.sh"; . "$SCRIPTS/lib/ilock.sh"
ilock_hold_for_switch
"$@"
X
# under_switch <title> <state> <change expected> <command...>: a holder of all instances runs it; the nested take is granted
under_switch() {
  local title=$1 state=$2 want=$3 out rc
  shift 3
  echo "-- under the hold of all instances: $title"
  $state
  rc=0; out=$(bash "$WORK/switch.sh" "$@" 2>&1 </dev/null) || rc=$?
  check_eq "granted" 0 "$rc"
  grep -qF -- "$want" "$CHANGES" && pass "made its change" || fail "$title: change missing: $(cat "$CHANGES") $out"
  grep -v "^held " "$CHANGES" | grep -q . && fail "$title: a change without a lock: $(cat "$CHANGES")" || pass "every change ran under the lock"
  flock -n -x "$HS_ILOCK_DIR/instance-all" true && pass "free again afterwards" || fail "$title: the lock stayed"
}
under_switch "enable" off "incus config set docker user.hs.managed_by=docker" $D enable --yes
under_switch "disable with its backup, whose own takes are granted too" on "manage-ct docker --delete --yes" $D disable --yes --confirm docker
under_switch "mount" on "manage-ct docker --add-storage shares media" $D mount media /media --as 1001:1001 --yes
under_switch "gpu on" on "incus config device add docker gpu" $D gpu on --yes
under_switch "remote attach" plain "incus config device add web remote-nas" $R attach nas web
under_switch "peer-change start attach" plain "incus config device add web remote-nas" bash "$SCRIPTS/peer-change.sh" start attach nas web
under_switch "peer-change start detach" attached "incus config device remove web remote-nas" bash "$SCRIPTS/peer-change.sh" start detach nas web

echo "-- the control: it is the inherited lock that grants it; without it the same command is refused"
off; rc=0; out=$(bash "$WORK/switch.sh" env -u HS_ILOCK_HELD $D enable --yes 2>&1 </dev/null) || rc=$?
[ "$rc" -ne 0 ] && grep -q "all instances are being changed by switch.sh" <<<"$out" && [ ! -s "$CHANGES" ] &&
  pass "refused, nothing changed" || fail "control (rc $rc): $out $(cat "$CHANGES")"

echo "-- blueprint apply: the real job turns Docker on with the real docker.sh under its hold of all instances"
mkdir -p "$WORK/bpl/jobs"
cat > "$WORK/bpl/pkg.sh" <<'FAKE'
#!/usr/bin/env bash
case "$1 ${2:-}" in
  "blueprint show") printf '%s\n' $'repo\tofficial' $'version\t1.0.0' $'tag\tv1.0.0' $'title\tDocker only' $'roles\thomeserver' $'added\tno' $'docker\twebui\tm' ;;
esac
FAKE
cat > "$WORK/bpl/job.sh" <<'FAKE'
hs_job_step() { :; }
hs_job_record() { case "$1" in result) echo "$4" > "$WORK/bpl/result.json" ;; esac; }
FAKE
printf '#!/usr/bin/env bash\nexit 0\n' > "$WORK/bpl/empty.sh"; chmod +x "$WORK"/bpl/*.sh
export WORK
printf 'role = "homeserver"\n' > "$WORK/bpl/machine.toml"
blueprint() {
  env -u HS_DOCKER_SCRIPT HS_CALLER=job HS_JOB_ID=J1 HS_PKG="$WORK/bpl/pkg.sh" HS_PARTS="$WORK/bpl/empty.sh" HS_APPS_LIST="$WORK/bpl/empty.sh" \
    HS_JOB_LIB="$WORK/bpl/job.sh" HS_JOBS_DIR="$WORK/bpl/jobs" HS_MACHINE_FILE="$WORK/bpl/machine.toml" HS_BUNDLE_NET=ok HS_LOCKED_MARKER="$WORK/bpl/locked" \
    HS_EVENT_NOROOT=1 HS_STATE_DB="$WORK/ev.db" bash "$SCRIPTS/blueprint-change.sh" run apply media --tag v1.0.0
}
off; rm -f "$WORK/bpl/result.json"
rc=0; out=$(blueprint 2>&1 </dev/null) || rc=$?
check_eq "blueprint apply ends well" 0 "$rc"
[ "$rc" = 0 ] || printf '%s\n' "$out" | tail -20
check_match "Docker was turned on by the job" '"docker":"done"' "$(cat "$WORK/bpl/result.json" 2>/dev/null)"
grep -qF "manage-ct --create docker --docker" "$CHANGES" && ! grep -q "^free " "$CHANGES" &&
  pass "the container was made, every change under the lock" || fail "changes: $(cat "$CHANGES") $out"
flock -n -x "$HS_ILOCK_DIR/instance-all" true && pass "free again afterwards" || fail "the lock stayed"

echo "-- the timer unit of remote shares, which a switch can start, takes no lock: it runs while all instances are held"
plain; rm -f "$WORK/ready" "$WORK/go"
bash "$WORK/switch.sh" bash "$WORK/other-change.sh" "$WORK/ready" "$WORK/go" & HOLDER=$!
timeout 10 bash -c 'while [ ! -e "$1" ]; do sleep 0.1; done' _ "$WORK/ready" || fail "the switch holder did not start"
rc=0; out=$(HS_CALLER=timer timeout 20 $R mount-all 2>&1 </dev/null) || rc=$?
check_eq "mount-all runs" 0 "$rc"
check_eq "and changes no instance" "" "$(cat "$CHANGES")"
rc=0; out=$($D migrate 2>&1 </dev/null) || rc=$?
check_eq "and so does docker migrate, which update runs" 0 "$rc"
let_go

# job_checked <title> <state> <job args or -> <command...>: held: refused before a job starts; free: the job is started
asjob() { env -u HS_DOCKER_NO_JOB HS_JOBS_DIR="$WORK/jobs" "$@" 2>&1 </dev/null; }
job_checked() {
  local title=$1 state=$2 want=$3 out rc
  shift 3
  echo "-- as a job: $title"
  $state; rm -f "$JOBARGS"; hold docker
  rc=0; out=$(asjob "$@") || rc=$?
  [ "$rc" -ne 0 ] && grep -q "'docker' is being changed by other-change.sh" <<<"$out" && ! grep -qE "^status.started|Started in the background" <<<"$out" &&
    pass "held: refused, not started" || fail "$title: held (rc $rc): $out"
  [ ! -e "$JOBARGS" ] && [ ! -s "$CHANGES" ] && pass "held: no job and no change" || fail "$title: job or change: $(cat "$JOBARGS" "$CHANGES" 2>/dev/null)"
  rc=0; out=$(asjob env HS_CALLER=web "$@") || rc=$?
  grep -qx $'status\trefused' <<<"$out" && grep -qx $'code\tinstance.busy' <<<"$out" && [ ! -e "$JOBARGS" ] &&
    pass "held: the interface gets the coded refusal" || fail "$title: web (rc $rc): $out"
  let_go
  $state; rm -f "$JOBARGS"
  rc=0; out=$(asjob "$@") || rc=$?
  check_eq "free: ends well" 0 "$rc"
  check_eq "free: the job is started" "$want" "$(job_args 2>/dev/null | paste -sd' ')"
  flock -n -x "$HS_ILOCK_DIR/instance/docker" true && pass "free: the starter keeps nothing" || fail "$title: the lock stayed"
}
S="bash $SCRIPTS/docker-setup.sh"
job_checked "enable" off "enable --yes --manager webui" $D enable --yes --job
job_checked "enable, Docker on already: the share apps" on "enable --yes" $D enable --yes --job
job_checked "the web start of the setup" off "enable --yes --manager webui" $S start setup --set dockerManager=webui
job_checked "mount" on "mount media /media --yes --as 1001:1001" $D mount media /media --as 1001:1001 --yes --job
job_checked "the web start of a mount" on "mount media /media --yes --as 1001:1001" $S start mount media --path /media --as 1001:1001

echo "-- plans of the web take no lock"
off; hold docker
rc=0; asjob $S plan setup --set dockerManager=webui >/dev/null || rc=$?
check_eq "plan setup while held" 0 "$rc"
let_go; on; hold docker
rc=0; asjob $S plan mount media --path /media --as 1001:1001 >/dev/null || rc=$?
check_eq "plan mount while held" 0 "$rc"
let_go

finish

#!/usr/bin/env bash
# hs sys ct plan|start (scripts/ct-change.sh): the plan of an instance change as data, and the change as a background job.
# Fake manage-ct.sh (dry run only), fake ct-bindings and fake systemd-run: no root, no Incus.
# start and stop run twice (check_path at the end): on the script alone, and on the built hobnix the script hands them to (#1342). The binary:
# HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/); without one that part is not run (CI runs it in the job rust).
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
flock_standin   # start and apply-create take the instance lock (Git Bash has no flock); tests/ct-instance-lock.sh has the exclusion
core_bin=${HOBNIX_BIN:-}
if [ -z "$core_bin" ] && [ "$(uname -s)" = Linux ]; then
  for c in "$ROOT/rust/target/debug/hobnix" "$ROOT/rust/target/release/hobnix"; do [ -x "$c" ] && { core_bin=$c; break; }; done
fi
export HS_PLAIN=1 HS_LANG=en
unset HS_CALLER HS_GUIDED_TTY HS_REQUEST_ID
# a HOBNIX_BIN that is no program: the script takes its own path even where a hobnix is on the PATH; only check_path core names the real one
export HOBNIX_BIN=$WORK/no-hobnix
BIN=$WORK/bin; mkdir -p "$BIN"
cat > "$BIN/systemd-run" <<FAKE
#!/usr/bin/env bash
printf "%s\\n" "\$*" >> "$WORK/jobcalls"
[ ! -e "$WORK/fail-systemd-run" ] || { echo "Failed to start transient service unit: stand-in" >&2; exit 1; }
FAKE
chmod +x "$BIN/systemd-run"
export PATH="$BIN:$PATH"

cat > "$WORK/manage-ct" <<'FAKE'
#!/usr/bin/env bash
echo "mc $*" >> "$(dirname "$0")/mccalls"
ct=$1; shift
if [ "$ct" = --create ]; then echo "  incus init images:debian/13 $1"; exit 0; fi
if [ "$ct" = nope ]; then echo "  ✗ '$ct' does not exist."; echo "    Fix: hs ct list"; exit 1; fi
dry=false; a=()
for x in "$@"; do if [ "$x" = --dry-run ]; then dry=true; else a+=("$x"); fi; done
case "${a[0]}" in
  --users) printf 'immich\t1000\t1000\tnode\npostgres\t999\t999\tpostgres\n' ;;
  --restore)
    if [ "${a[1]}" = nope ]; then echo "  ✗ '$ct' has no snapshot called 'nope'." ; exit 1; fi
    echo "  (newer snapshot, must be deleted to go back further:)"
    echo "  incus snapshot delete $ct auto-2"
    echo "  incus snapshot restore $ct ${a[1]}" ;;
  --delete-snapshot) echo "  incus snapshot delete $ct ${a[1]}" ;;
  --snapshot) echo "  incus snapshot create $ct ${a[1]:-manual-x}" ;;
  --start|--stop|--restart) echo "  incus ${a[0]#--} $ct"; [ "${a[1]:-}" != --keep-off ] || echo "  incus config unset $ct boot.autostart" ;;
  --remove-storage) echo "  incus config device remove $ct ${a[1]}" ;;
  --set) echo "  incus config set $ct limits.memory=${a[1]#ram=}MiB" ;;
  --update) echo "  incus snapshot create $ct before-update-x"; echo "  incus exec $ct -- update" ;;
  --delete) echo "Delete '$ct' with all its snapshots. Attached storage stays:"; echo "  /bulk/shares/media -> /media"; echo "  incus delete -f $ct"
            $dry || { for x in "$@"; do [ "$x" = --yes ] && echo "yes given" >> "$(dirname "$0")/yes"; done; } ;;
  --add-storage) echo "  incus storage volume attach default ${a[2]} $ct ${a[2]} ${a[3]}" ;;
esac
FAKE
cat > "$WORK/ct-bindings" <<'FAKE'
#!/usr/bin/env bash
printf 'media\tshares\tbulk\t/bulk/shares/media\t/media\tread\toff\toff\tmedia\t1\tdata-01\tsonarr(rw)\nphotos\tsensitive\tbulk\t/x\t/y\twrite\toff\ton\tp\t1\tdata-01\t-\n'
FAKE
cat > "$WORK/ct-update-all" <<'FAKE'
#!/usr/bin/env bash
# stand-in for ct-update-all.sh: the plain output of its --dry-run (heading, the names as notes, a section per container)
echo "$*" >> "$(dirname "$0")/updall-args"
[ -z "${NONE:-}" ] || { echo "    No running container to update."; exit 0; }
printf '\n── Containers to update: 2 ──\n    immich\n    jellyfin\n'
for c in immich jellyfin; do printf '\n── %s ──\n      incus snapshot create %s before-update-x\n' "$c" "$c"; done
echo "    Dry run: nothing was changed."
FAKE
chmod +x "$WORK/ct-update-all"
export HS_CT_UPDATE_ALL=$WORK/ct-update-all
chmod +x "$WORK/manage-ct" "$WORK/ct-bindings"
export HS_MANAGE_CT=$WORK/manage-ct HS_CT_BINDINGS=$WORK/ct-bindings

run() { rc=0; out=$(timeout 20 bash "$SCRIPTS/ct-change.sh" "$@" </dev/null 2>/dev/null) || rc=$?; }
has() { grep -q -- "$1" <<<"$out"; }

echo "-- something is missing: exit 2"
run plan immich restore
check_eq "restore without a snapshot" "2 status	needs
needs	snapshot" "$rc $out"
run plan immich add-storage --kind fast
check_eq "add-storage names what is missing" "2 status	needs
needs	name
needs	path" "$rc $out"

echo "-- a plain change: no danger, no name to type"
run plan immich start
check_eq "start: exit 0" 0 "$rc"
has '^heading	start immich$' && has '^command	incus start immich$' && pass "start: heading and command" || fail "start: $out"
has '^danger' && fail "start has no danger line" || pass "no danger line"
has '^confirm_name' && fail "start needs no typed name" || pass "no confirm_name"
run plan immich stop
has '^note	Services that go down: immich, postgres$' && pass "stop names the services that go down" || fail "stop: $out"
run plan immich snapshot --label before
has '^command	incus snapshot create immich before$' && pass "snapshot with a label" || fail "snapshot: $out"

echo "-- what cannot be undone is red and needs the name"
run plan immich restore --snapshot manual-1
check_eq "restore: exit 0" 0 "$rc"
has '^danger	.*goes back to .manual-1.*1 newer snapshot' && has '^confirm_name	immich$' && pass "danger line and the name to type" || fail "restore: $out"
has '^command	incus snapshot delete immich auto-2$' && has '^command	incus snapshot restore immich manual-1$' && pass "the commands, in order" || fail "restore commands: $out"
has '^command	.*(newer' && fail "a remark is no command" || pass "remarks are not commands"
run plan immich delete-snapshot --snapshot manual-1
has '^danger	The snapshot .manual-1. of .immich. is deleted for good' && has '^confirm_name	immich$' && pass "delete snapshot is red" || fail "delete: $out"

echo "-- a refusal"
run plan immich restore --snapshot nope
check_eq "exit 1" 1 "$rc"
has '^status	refused$' && has "^reason	.*no snapshot called 'nope'" && pass "the reason is the script's" || fail "refusal: $out"
run plan Bad_Name start
check_eq "a bad instance name" 1 "$rc"
run plan immich fly
check_eq "an unknown action" 1 "$rc"
run plan immich start --bogus
check_eq "an unknown option" 1 "$rc"

echo "-- remove storage warns about other users of the folder"
run plan immich remove-storage --device media
has '^warn	Also mounted in: sonarr(rw)$' && has '^note	The data stays' && pass "warning with the other instance" || fail "remove: $out"
run plan immich remove-storage --device photos
has '^warn' && fail "no warning for a private folder" || pass "no warning when nobody else mounts it"

echo "-- start"
run start immich restore --snapshot manual-1
check_eq "start without the name is refused" 1 "$rc"
has 'type the name to confirm: immich' && pass "and says what to type" || fail "start: $out"
[ ! -s "$WORK/jobcalls" ] && pass "no job was started" || fail "a job was started"
run start immich restore --snapshot manual-1 --confirm immich
check_eq "start with the name: exit 0" 0 "$rc"
has '^status	started$' && has '^unit	hs-job-ct-restore-immich-' && pass "a job unit is printed" || fail "start: $out"
grep -q -- '--restore manual-1' "$WORK/jobcalls" && pass "the job runs manage-ct.sh --restore" || fail "job: $(cat "$WORK/jobcalls")"
run start immich restart
check_eq "a plain change starts without a name" 0 "$rc"


echo "-- settings, fixed address, update, delete, create"
run plan immich set
check_eq "set without a setting" "2 status	needs
needs	setting" "$rc $out"
run plan immich set --ram abc
check_eq "a bad number is refused" 1 "$rc"
run plan immich set --ram 4096 --autostart yes
check_eq "set: exit 0" 0 "$rc"
has '^step	memory limit: 4096 MiB$' && has '^step	start at boot: on$' && has '^command	incus config set immich limits.memory=4096MiB$' && pass "set: the steps and the command" || fail "set: $out"
has '^danger' && fail "set is not red" || pass "set is not red"
run plan immich set --autostart off
has '^step	start at boot: off$' && pass "set autostart off: the step" || fail "set autostart off: $out"
run plan immich set --autostart maybe
check_eq "set autostart maybe is refused" 1 "$rc"
run plan immich stop --autostart off
has '^step	stop the instance$' && has '^step	keep it off at boot$' && pass "stop --autostart off: the extra step" || fail "stop keep off: $out"
grep -q 'mc immich --stop --keep-off' "$WORK/mccalls" && pass "stop --autostart off asks manage-ct for --keep-off" || fail "keep-off not passed"
run plan immich stop --autostart on
check_eq "stop --autostart on is refused" 1 "$rc"
run plan immich restart --autostart off
check_eq "restart --autostart off is refused" 1 "$rc"
run plan immich stop
has 'keep it off' && fail "plain stop has no keep-off step" || pass "plain stop has no keep-off step"
run plan immich ip
check_eq "ip without an address" "2 status	needs
needs	address" "$rc $out"
run plan immich update
has '^long	yes$' && has '^command	incus snapshot create immich before-update-x$' && pass "update: long, snapshot first" || fail "update: $out"
run plan immich delete
check_eq "delete: exit 0" 0 "$rc"
has '^danger	.immich. is deleted with all its snapshots' && has '^confirm_name	immich$' && pass "delete is red and needs the name" || fail "delete: $out"
has '^command	incus delete -f immich$' && ! has '^command	/bulk' && pass "only commands are commands" || fail "delete commands: $out"
run start immich delete
check_eq "delete without the name is refused" 1 "$rc"
run start immich delete --confirm immich
check_eq "delete with the name starts a job" 0 "$rc"
grep -q -- '--delete --yes' "$WORK/jobcalls" && pass "the job passes --yes (it cannot ask)" || fail "job: $(cat "$WORK/jobcalls")"
run plan newone create --type docker --ram 2048
check_eq "create: exit 0" 0 "$rc"
has '^heading	create newone (docker)$' && has '^command	incus init images:debian/13 newone$' && has '^note	No fixed address yet' && pass "create: heading, command, note" || fail "create: $out"
run plan newone create --type toaster
check_eq "an unknown type" 1 "$rc"
echo "-- update all"
run plan all update-all
check_eq "update-all: exit 0" 0 "$rc"
has '^heading	update all running instances (2)$' && has '^step	snapshot immich, then update' && has '^step	snapshot jellyfin, then update' && has '^long	yes$' && pass "update-all: the instances, long" || fail "update-all: $out"
has '^warn	Every instance is snapshotted first' && pass "update-all warns" || fail "update-all warn: $out"
has '^danger' && fail "update-all is not red" || pass "update-all: no danger line, no name to type"
run start all update-all
check_eq "update-all starts a job" 0 "$rc"
grep -q -- 'ct-update-all.*--yes immich jellyfin' "$WORK/jobcalls" && pass "the job updates exactly the planned list" || fail "update-all job: $(cat "$WORK/jobcalls")"
run plan immich update-all
check_eq "update-all needs the instance 'all'" 1 "$rc"
run plan all update
check_eq "'all' is only for update-all" 1 "$rc"
NONE=1 run plan all update-all
check_eq "nothing running is refused" 1 "$rc"
has 'No running container' && pass "update-all: reason" || fail "update-all none: $out"
check_match "nothing running is refused with ct.none-running" $'code	ct.none-running' "$out"
python3 "$SCRIPTS/errors-doc-gen.py" codes | grep -qxF ct.none-running && pass "ct.none-running is catalogued" || fail "ct.none-running is not in the catalogue"

echo "-- create with a network profile and bindings"
run plan newone create --profile home --bind shares:media:/media:ro --bind fast:data:/data
check_eq "create with profile and bindings: exit 0" 0 "$rc"
has '^note	On the network (profile) home\.$' && has '^step	bind shares media at /media (read only)$' && has '^step	bind fast data at /data$' && pass "profile note and a step per binding" || fail "bind plan: $out"
grep -q -- '--create newone --profile home --dry-run' "$WORK/mccalls" && pass "the dry run gets --profile" || fail "calls: $(cat "$WORK/mccalls")"
for bad in 'shares:media' 'shares:media:media' 'shares:media:/a/../b' 'other:x:/x' 'shares:me;dia:/x' 'shares:media:/m:rw'; do
  run plan newone create --bind "$bad"
  check_eq "bad binding '$bad' is refused" 1 "$rc"
done
run plan newone create --bind shares:media:/a --bind fast:media:/b
check_eq "two bindings with one name" 1 "$rc"
run plan newone create --type vm --bind shares:media:/media
check_eq "bulk folders into a VM are refused" 1 "$rc"
run plan newone create --type vm --bind fast:data:/data
check_eq "a fast volume into a VM is fine" 0 "$rc"
run plan newone create --profile 'a b'
check_eq "a bad profile name" 1 "$rc"
run plan immich start --profile home
check_eq "--profile only for create" 1 "$rc"
run plan immich start --bind fast:x:/x
check_eq "--bind only for create" 1 "$rc"
: > "$WORK/jobcalls"
run start newone create --profile home --bind fast:data:/data
check_eq "start create with bindings: exit 0" 0 "$rc"
grep -q -- 'ct-change.sh apply-create --create newone --profile home --bind fast:data:/data' "$WORK/jobcalls" && pass "the job is apply-create" || fail "job: $(cat "$WORK/jobcalls")"
: > "$WORK/mccalls"
bash "$SCRIPTS/ct-change.sh" apply-create --create newone --profile home --bind fast:data:/data --bind shares:media:/media:ro >/dev/null
check_eq "create, then each binding" "mc --create newone --profile home
mc newone --add-storage fast data /data
mc newone --add-storage shares media /media --readonly" "$(cat "$WORK/mccalls")"
: > "$WORK/jobcalls"
run start newone create --type docker
grep -q -- 'manage-ct --create newone --docker' "$WORK/jobcalls" && pass "without bindings the job is manage-ct.sh as before" || fail "job: $(cat "$WORK/jobcalls")"
echo "-- create a VM: disk placement (--pool) and an installer image (--iso), issues #258 and #259"
cat > "$WORK/ct-pools" <<'FAKE'
#!/usr/bin/env bash
printf 'default\tzfs\tfast\t53687091200\t107374182400\t-\nbulk1\tdir\tbulk\t2199023255552\t4398046511104\t/bulk/data-01/incus\n'
FAKE
chmod +x "$WORK/ct-pools"
export HS_CT_POOLS=$WORK/ct-pools HS_ISO_DIR=$WORK/isos
mkdir -p "$HS_ISO_DIR"; printf 'x' > "$HS_ISO_DIR/win.iso"; printf 'x' > "$HS_ISO_DIR/deb.iso"; printf 'verified=yes\n' > "$HS_ISO_DIR/deb.iso.meta"
: > "$WORK/mccalls"
run plan vm1 create --type vm --pool bulk1 --disk 100 --iso deb.iso
check_eq "vm on a bulk pool with an image: exit 0" 0 "$rc"
grep -q -- "--create vm1 --vm --pool bulk1 --iso $HS_ISO_DIR/deb.iso --disk 100 --dry-run" "$WORK/mccalls" && pass "the dry run gets --pool and the full image path" || fail "calls: $(cat "$WORK/mccalls")"
has '^note	The disk lives on the bulk pool "bulk1", 2.0T free' && pass "the plan says where the disk lives and how much is free" || fail "pool note: $out"
has '^step	attach the image deb.iso' && pass "the plan attaches the image" || fail "iso step: $out"
check_eq "a checked image has no warning" 0 "$(grep -c '^warn' <<<"$out")"
run plan vm1 create --type vm --iso win.iso
has '^warn	The image win.iso was added without a checksum' && pass "an unchecked image warns" || fail "unchecked: $out"
run plan vm1 create --type vm --pool default --disk 80
check_eq "a disk that does not fit the pool is refused" 1 "$rc"
has 'does not fit' && pass "...and says why" || fail "fit: $out"
run plan vm1 create --type vm --pool nope
check_eq "an unknown pool is refused" 1 "$rc"
check_match "an unknown pool is refused with ct.pool-unknown" $'code	ct.pool-unknown' "$out"
python3 "$SCRIPTS/errors-doc-gen.py" codes | grep -qxF ct.pool-unknown && pass "ct.pool-unknown is catalogued" || fail "ct.pool-unknown is not in the catalogue"
run plan vm1 create --type container --iso deb.iso
check_eq "an image for a container is refused" 1 "$rc"
run plan vm1 create --type vm --iso gone.iso
has 'no image called' && pass "an image that is not in the library is refused" || fail "gone: $out"
run plan vm1 create --type vm --iso ../x.iso
check_eq "a path as image name is refused" 1 "$rc"
run plan immich set --pool bulk1
check_eq "--pool only for create" 1 "$rc"
: > "$WORK/jobcalls"
run start vm1 create --type vm --pool bulk1 --iso deb.iso
grep -q -- "manage-ct --create vm1 --vm --pool bulk1 --iso $HS_ISO_DIR/deb.iso" "$WORK/jobcalls" && pass "the job is manage-ct.sh with pool and image" || fail "job: $(cat "$WORK/jobcalls")"

# check_path bash|core: start and stop as the web sees them, the same on both paths: the lines and their order, the exit code, standard error.
# What happens behind them (records, events, the form of the unit name) is not compared; the unit printed is the one systemd-run was given.
# core: a stand-in Incus that knows immich only, this manage-ct.sh stand-in for the services that go down, the systemd-run stand-in above.
mkdir -p "$WORK/core-scripts" "$WORK/state"
cp "$WORK/manage-ct" "$WORK/core-scripts/manage-ct.sh"
# lib/job-bump.sh stand-in: one line per count of reads:jobs-records (tests/change-counters.sh runs the real one)
mkdir -p "$WORK/core-scripts/lib"
printf '#!/usr/bin/env bash\necho bump >> "%s"\n' "$WORK/bumps" > "$WORK/core-scripts/lib/job-bump.sh"
fake_incus "$BIN/incus-core" <<'FAKE'
case "$1" in list) echo '[{"name":"immich","type":"container","status":"Stopped","expanded_devices":{}}]' ;; esac
FAKE
printf '#!/usr/bin/env bash\necho inactive\nexit 3\n' > "$BIN/systemctl-core"; chmod +x "$BIN/systemctl-core"
prun() {   # prun <ct-change.sh arguments>: rc, stdout in $out and $WORK/out, stderr in $WORK/err
  rc=0
  env ${penv[@]+"${penv[@]}"} timeout 20 bash "$SCRIPTS/ct-change.sh" "$@" </dev/null >"$WORK/out" 2>"$WORK/err" || rc=$?
  out=$(cat "$WORK/out")
}
answer() {   # answer "what" <exit> <stdout> [<stderr>]
  check_eq "$P: $1: exit" "$2" "$rc"
  check_eq "$P: $1: stdout" "$3" "$out"
  check_eq "$P: $1: stderr" "${4:-}" "$(cat "$WORK/err")"
}
started() {   # started "what": status started and the unit that systemd-run was given, nothing on stderr
  local unit
  unit=$(sed -n 's/^unit\t//p' <<<"$out")
  check_eq "$P: $1: exit" 0 "$rc"
  check_eq "$P: $1: status started, then the unit" "status${T}started
unit${T}$unit" "$out"
  check_match "$P: $1: the unit is a job unit" '^hs-job-[a-z0-9-]+$' "$unit"
  check_eq "$P: $1: stderr" "" "$(cat "$WORK/err")"
  check_eq "$P: $1: one unit, the one printed" "--unit=$unit" "$(grep -o -- '--unit=[^ ]*' "$WORK/jobcalls" | paste -sd' ' -)"
}
T=$'\t'
check_path() {
  P=$1
  penv=()
  [ "$P" = bash ] || penv=(HOBNIX_BIN="$core_bin" HS_SCRIPTS="$WORK/core-scripts" HS_INCUS="$BIN/incus-core" HS_SYSTEMCTL="$BIN/systemctl-core"
    HS_STATE_DIR="$WORK/state" HS_STATE_DB="$WORK/state/state.db" HS_EVENT_NOROOT=1 HS_JOB_NOBUMP=1 HS_LIVE_LOG="$WORK/live.log"
    HS_RUN_DIR="$WORK/run" HS_LOCK="$WORK/run/storage.lock" HS_LOCK_ADMIN="$WORK/run/storage-admin.lock")
  prun plan immich start
  answer "plan start" 0 "status${T}ok
heading${T}start immich
step${T}start the instance
command${T}incus start immich
long${T}no"
  prun plan immich stop
  answer "plan stop" 0 "status${T}ok
heading${T}stop immich
step${T}stop the instance
note${T}Services that go down: immich, postgres
command${T}incus stop immich
long${T}no"
  for off in off no; do
    prun plan immich stop --autostart "$off"
    answer "plan stop --autostart $off" 0 "status${T}ok
heading${T}stop immich
step${T}stop the instance
step${T}keep it off at boot
note${T}Services that go down: immich, postgres
command${T}incus stop immich
command${T}incus config unset immich boot.autostart
long${T}no"
  done
  for verb in plan start; do
    : > "$WORK/jobcalls"
    prun "$verb" nope start
    answer "$verb of an unknown instance" 1 "status${T}refused
reason${T}'nope' does not exist.
reason${T}Fix: hs ct list"
    check_eq "$P: $verb of an unknown instance: no job" "" "$(cat "$WORK/jobcalls")"
  done
  for a in start stop "stop --autostart off"; do
    : > "$WORK/jobcalls"
    rm -f "$HS_JOBS_DIR"/*.json   # a bash unit is named to the second: the record of the run before may have the same one
    : > "$WORK/bumps"
    read -ra words <<<"$a"
    prun start immich "${words[@]}"
    started "start $a"
    # core: the record is written twice (the claim, then its unit), and each write counts reads:jobs-records up (the web reads the records again)
    [ "$P" = bash ] || check_eq "$P: start $a: reads:jobs-records counted up per record write" 2 "$(wc -l < "$WORK/bumps" | tr -d ' ')"
    # the row key of the record (web/src/pages/instances/pending.js), found by the unit printed
    record=$(grep -l -- "\"unit\": \"$(sed -n 's/^unit\t//p' <<<"$out")\"" "$HS_JOBS_DIR"/*.json)
    check_eq "$P: start $a: the record's key" "\"key\": \"ct immich ${words[0]}\"" "$(grep -o '"key": [^,]*' "$record")"
  done
  : > "$WORK/jobcalls"; : > "$WORK/fail-systemd-run"
  prun start immich stop
  rm -f "$WORK/fail-systemd-run"
  answer "a unit that systemd-run refuses (stderr: what systemd-run said)" 1 "status${T}refused
reason${T}the job could not be started
code${T}job.start-failed" "Failed to start transient service unit: stand-in"
  # a restart stays on bash: its job (manage-ct.sh) holds immich; a start or stop on either path is refused before it starts a job
  if real_flock; then
    hold_instance immich
    HOLDER_BUSY=${HOLDER_BUSY_JOB/\'web\'/\'immich\'}
    for a in stop start; do
      : > "$WORK/jobcalls"
      prun start immich "$a"
      check_busy "$P: $a while a bash restart holds immich: refused"
      check_eq "$P: $a while a bash restart holds immich: no job" "" "$(cat "$WORK/jobcalls")"
    done
    prun plan immich stop
    check_eq "$P: a plan while it is held takes nothing" 0 "$rc"
    release_instance
  else
    skip "$P: no flock (Linux only): a held instance not checked"
  fi
}
echo "-- start and stop on the script alone (hobnix not found)"
check_path bash
if [ -n "$core_bin" ]; then
  echo "-- start and stop handed to hobnix ($core_bin)"
  [ -x "$core_bin" ] || { fail "HOBNIX_BIN is not a program: $core_bin"; finish; exit 1; }
  check_path core
  echo "-- core: a request id that was sent twice names the job of the first"
  : > "$WORK/jobcalls"
  penv+=(HS_REQUEST_ID=click-1342)
  prun start immich start; first=$out
  prun start immich start
  check_eq "core: the same answer twice" "$first" "$out"
  check_eq "core: one job" 1 "$(grep -c -- '--unit=' "$WORK/jobcalls")"
else
  echo "  note  the core path of start and stop is not run here: no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"
fi

echo "-- the registry rows"
check_out "hs sys ct plan runs it" "status	ok" env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys ct plan immich start
finish

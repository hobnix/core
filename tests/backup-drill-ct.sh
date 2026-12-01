#!/usr/bin/env bash
# hs backup drill ct: restore a container from restic into a throwaway Incus instance, boot it, delete it.
# A fake restic and a fake incus (HS_INCUS); no root, no real Incus; the instance locks are real (flock, Linux). What the fakes cannot tell: whether a real
# Incus accepts the image and the id shift (see CLAUDE.md, "Container restore drill").
set -uo pipefail
. "$(dirname "$0")/lib.sh"
if ! command -v flock >/dev/null 2>&1 || [ ! -r /proc/self/fdinfo/0 ]; then skip "no flock or no /proc/self/fdinfo (Linux only): the drills take instance locks"; finish; exit $?; fi

BIN=$WORK/bin; mkdir -p "$BIN"
export HS_STATE_DIR=$WORK/state HS_BACKUP_NO_MOUNT=1 HS_BACKUP_MOUNT=$WORK/mnt HS_BACKUP_CACHE=$WORK/cache HS_PLAIN=1
export HS_INCUS_ROOT=$WORK/incus HS_DRILL_TMP=$WORK/dtmp HS_DRILL_WAIT=4 HS_RUN_DIR=$WORK/run
export FAKEDIR=$WORK/fake LOG=$WORK/calls.log
export HS_ILOCK_DIR=$WORK/lock HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin
unset HS_ILOCK_HELD HS_ILOCK_VIA HS_CALLER HS_JOB_UNIT HS_JOB_ID
mkdir -p "$HS_STATE_DIR" "$WORK/mnt/restic" "$FAKEDIR"
: > "$LOG"; : > "$FAKEDIR/instances"; : > "$FAKEDIR/images"
echo x > "$WORK/mnt/restic/config"; echo pw > "$HS_STATE_DIR/restic-password"
export PATH="$BIN:$PATH"

cat > "$BIN/restic" <<'FAKE'
#!/usr/bin/env bash
[ "$1" = -r ] && shift 2; [ "$1" = --password-file ] && shift 2
cmd=$1; shift
echo "restic $cmd $*" >> "$LOG"
case "$cmd" in
  snapshots)
    if [ -n "${FAKE_PARTIAL:-}" ]; then
      printf '[{"id":"ppp0","time":"2026-09-01T00:00:00Z","tags":["ct:part"]},{"id":"ppp1","time":"2026-10-02T00:00:00Z","tags":["ct:part","partial"]}]
'; exit 0
    fi
    if [ -n "${FAKE_AGE:-}" ]; then
      t=$(date -u -d "$FAKE_AGE days ago" +%Y-%m-%dT%H:%M:%S.123456789+00:00)
      printf '[{"id":"aaa1","time":"%s","tags":["ct:big"]},{"id":"aaa2","time":"%s","tags":["ct:small"]}]\n' "$t" "$t"; exit 0
    fi
    printf '[{"id":"aaa0","time":"2026-09-01T00:00:00Z","tags":["ct:small"]},{"id":"aaa1","time":"2026-10-01T00:00:00Z","tags":["ct:big"]},{"id":"aaa2","time":"2026-10-02T00:00:00Z","tags":["ct:small"]},{"id":"hhh1","time":"2026-10-02T00:00:00Z","tags":["host"]}]\n' ;;
  stats)
    id=${!#}
    if [ -n "${FAKE_HUGE:-}" ]; then echo '{"total_size": 900000000000000000}'; exit 0; fi
    case "$id" in aaa1) echo '{"total_size": 900}' ;; aaa2) echo '{"total_size": 100}' ;; *) echo '{"total_size": 5}' ;; esac ;;
  restore)
    id=$1; shift; target=""; tag=""
    while [ $# -gt 0 ]; do case "$1" in --target) target=$2; shift 2 ;; --tag) tag=$2; shift 2 ;; --include) shift 2 ;; *) shift ;; esac; done
    [ -z "${FAKE_RESTORE_FAIL:-}" ] || exit 1
    case "$id" in
      ppp1)
        # a partial snapshot: only the included path and the dump files, no etc, no boot
        root=$target$HS_INCUS_ROOT/part/rootfs
        mkdir -p "$root/var/backups/hs"
        [ -n "${FAKE_MISSING:-}" ] || { mkdir -p "$root/srv/app/sub"; echo conf > "$root/srv/app/conf"; echo more > "$root/srv/app/sub/f"; }
        [ -z "${FAKE_EMPTYPATH:-}" ] || { : > "$root/srv/app/conf"; rm -f "$root/srv/app/sub/f"; }
        [ -n "${FAKE_NODUMP:-}" ] || { echo "create table t;" > "$root/var/backups/hs/db.sql"; [ -z "${FAKE_EMPTYDUMP:-}" ] || : > "$root/var/backups/hs/db.sql"; } ;;
      aaa1|aaa2)
        name=small; [ "$id" = aaa1 ] && name=big
        root=$target$HS_INCUS_ROOT/$name/rootfs
        mkdir -p "$root/bin" "$root/var/lib"
        [ -n "${FAKE_NOETC:-}" ] || { mkdir -p "$root/etc"; echo "$name" > "$root/etc/hostname"; }
        echo data > "$root/var/lib/file" ;;
      latest)
        [ "$tag" = host ] || exit 1
        d=$target$HS_STATE_DIR/backup-dc; mkdir -p "$d" "$target/pk/private"
        if [ -n "${FAKE_DC_BAD:-}" ]; then echo nothing > "$target/pk/private/other.txt"; else echo ldb > "$target/pk/private/sam.ldb"; fi
        if [ -n "${FAKE_DC_MANY:-}" ]; then
          # sam.ldb first, then a listing far larger than a pipe buffer: tar is still writing when grep -q has its match
          pad=$(printf 'x%.0s' $(seq 1 200))
          for n in $(seq 1 1500); do : > "$target/pk/private/${pad}_$n"; done
          ( cd "$target/pk" && { echo private/sam.ldb; ls private | grep -v '^sam\.ldb$' | sed 's|^|private/|'; } > "$target/list" &&
            tar -cjf "$d/domain-backup.tar.bz2" -T "$target/list" )
        else
          tar -cjf "$d/domain-backup.tar.bz2" -C "$target/pk" private
        fi ;;
    esac ;;
esac
FAKE
cat > "$BIN/incus" <<'FAKE'
#!/usr/bin/env bash
echo "incus $*" >> "$LOG"
case "$1" in
  init) changed=$3 ;; start|stop) changed=$2 ;; delete) changed=$3 ;; *) changed="" ;;
esac
if [ -n "$changed" ]; then
  if flock -n -x "$HS_ILOCK_DIR/instance/$changed" true 2>/dev/null || [ ! -e "$HS_ILOCK_DIR/instance/$changed" ]; then state=free; else state=locked; fi
  echo "$1 $changed $state" >> "$FAKEDIR/locks"
fi
case "$1" in
  list) cat "$FAKEDIR/instances" ;;
  info) [ "$2" != dc1 ] || [ -n "${FAKE_DC:-}" ]; exit $? ;;
  delete) sed -i "/^${3}\$/d" "$FAKEDIR/instances" ;;
  image)
    case "$2" in
      import) tar -tzf "$3" | grep -qx metadata.yaml && tar -tzf "$3" | grep -q '^rootfs/etc/hostname$' || exit 1
              tar -tzf "$3" | grep -q '^rootfs/proc' || exit 1
              echo "$5" >> "$FAKEDIR/images" ;;
      delete) grep -qx "$3" "$FAKEDIR/images" || exit 1; sed -i "/^${3}\$/d" "$FAKEDIR/images" ;;
    esac ;;
  init) case "$*" in *--no-profiles*) ;; *) exit 1 ;; esac
        # Incus 7: an instance without profiles needs its root disk made by init itself (--storage)
        case " $* " in *" --storage "*|*" -s "*) ;; *) echo "Error: Failed creating instance record: Failed initializing instance: Failed getting root disk: No root device could be found" >&2; exit 1 ;; esac
        case "$*" in *network*|*nic*) exit 1 ;; esac
        echo "$3" >> "$FAKEDIR/instances"; rm -f "$FAKEDIR/started" ;;
  config) ;;
  start) touch "$FAKEDIR/started" ;;
  exec)
    shift 2; [ "$1" = -- ] && shift
    case "$1" in
      true) [ -z "${FAKE_BOOT_FAIL:-}" ] || exit 1
            [ -z "${FAKE_HANG:-}" ] || { sleep 3; exit 1; }
            [ -f "$FAKEDIR/started" ] ;;
      systemctl) echo degraded ;;
    esac ;;
esac
exit 0
FAKE
chmod +x "$BIN/restic" "$BIN/incus"
export HS_INCUS=$BIN/incus
hsb() { bash "$SCRIPTS/backup.sh" "$@"; }
# holder <script that takes>: another process that holds until `release` (30 s at most)
holder() {
  rm -f "$WORK/holder.ready"; : > "$WORK/holder.keep"
  timeout 30 bash -c '. "$1"; '"$1"' || exit 1; : > "$2.ready"; for _ in {1..250}; do [ -e "$2.keep" ] || break; sleep 0.1; done'     holder.sh "$SCRIPTS/lib/ilock.sh" "$WORK/holder" > "$WORK/holder.out" 2>&1 &
  holder_pid=$!
  for _ in {1..100}; do [ ! -e "$WORK/holder.ready" ] || return 0; sleep 0.1; done
  fail "the holder did not start: $(cat "$WORK/holder.out")"
}
release() { rm -f "$WORK/holder.keep"; wait "$holder_pid" 2>/dev/null || true; }
st() { sed -n "s/^$1=//p" "$HS_STATE_DIR/backup.state" 2>/dev/null | tail -n1; }
clean() { [ ! -s "$FAKEDIR/instances" ] && [ ! -s "$FAKEDIR/images" ] && [ -z "$(ls -A "$HS_DRILL_TMP" 2>/dev/null)" ]; }

printf 'big\nsmall\n' > "$HS_STATE_DIR/backup-instances"   # both containers are in the backup (a pick without a name takes only these)
echo "-- rotation: the smaller container first, then the other, then the oldest again"
check "first drill works" hsb drill ct
check_eq "the smaller one came first" small "$(st drill_ct_name)"
check "the throwaway instance, its image and the temp folder are gone" clean
check "the newest snapshot of the tag was restored (not the old one)" grep -q "^restic restore aaa2 " "$LOG"
check "the instance got no profiles (no network card)" grep -q "^incus init hs-drill-img-small hs-drill-small --no-profiles" "$LOG"
check "the root disk comes from init (--storage), not from a later device add" bash -c "grep -q '^incus init .* --storage default ' $LOG && ! grep -q '^incus config device add' $LOG"
check "the instance was started and run" grep -q "^incus exec hs-drill-small -- true" "$LOG"
check "ok time is recorded" test -n "$(st drill_ct_ok)"
check "no domain controller here: no dc state" test -z "$(st drill_dc_ok)"
check "second drill works" hsb drill ct
check_eq "the other one is next" big "$(st drill_ct_name)"
check "third drill works" hsb drill ct
check_eq "and then the longest ago again" small "$(st drill_ct_name)"
check_eq "three tries recorded" 3 "$(wc -l < "$HS_STATE_DIR/backup-drill-ct" | tr -d ' ')"

echo "-- a named container, an unknown one"
check "drill ct big" hsb drill ct big
check_eq "recorded" big "$(st drill_ct_name)"
check_out "an unknown container is an error" "No backup of a container called nope" hsb drill ct nope
check_eq "and exits 1" 1 "$(hsb drill ct nope >/dev/null 2>&1; echo $?)"
check "the plain file drill is still routed (numeric argument checked)" bash -c "! bash '$SCRIPTS/backup.sh' drill x"

echo "-- failures clean up and do not count"
before=$(st drill_ct_ok)
sleep 1
FAKE_BOOT_FAIL=1 hsb drill ct small >/dev/null 2>&1; rc=$?
check_eq "a container that does not boot fails the drill" 1 "$rc"
check "nothing is left behind" clean
check_eq "drill_ct_ok did not move" "$before" "$(st drill_ct_ok)"
check_eq "the try is recorded as failed" failed "$(tail -n1 "$HS_STATE_DIR/backup-drill-ct" | awk '{print $3}')"
check_eq "a restore that fails fails the drill" 1 "$(FAKE_RESTORE_FAIL=1 hsb drill ct small >/dev/null 2>&1; echo $?)"
check "and leaves nothing" clean
check_eq "a snapshot without a root file system fails" 1 "$(FAKE_NOETC=1 hsb drill ct small >/dev/null 2>&1; echo $?)"
check "and leaves nothing" clean
check_out "too little space is said" "needs about" env FAKE_HUGE=1 bash "$SCRIPTS/backup.sh" drill ct small
check "and leaves nothing" clean
echo "dc1" > "$FAKEDIR/instances"; echo "hs-drill-old" >> "$FAKEDIR/instances"
echo "hs-drill-img-small" >> "$FAKEDIR/images"
hsb drill ct small >/dev/null 2>&1
check "a leftover drill instance of a killed run is swept, other instances stay" bash -c "grep -qx dc1 '$FAKEDIR/instances' && ! grep -q hs-drill '$FAKEDIR/instances' && [ ! -s '$FAKEDIR/images' ]"
: > "$FAKEDIR/instances"

echo "-- termination (Ctrl-C / systemd stop) in the middle of the boot wait"
FAKE_HANG=1 bash "$SCRIPTS/backup.sh" drill ct small >/dev/null 2>&1 &
pid=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do grep -q "^incus exec hs-drill-small -- true" "$LOG" && break; sleep 0.3; done
kill -TERM "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
check "instance, image and temp folder are removed" clean

echo "-- domain controller backup file"
FAKE_DC=1 hsb drill ct small >/dev/null 2>&1; rc=$?
check_eq "with a good domain backup the drill passes" 0 "$rc"
check "drill_dc_ok is recorded" test -n "$(st drill_dc_ok)"
check "temp folder removed" clean
ok_before=$(st drill_ct_ok); dc_before=$(st drill_dc_ok); sleep 1
FAKE_DC=1 FAKE_DC_BAD=1 hsb drill ct small >/dev/null 2>&1; rc=$?
check_eq "a domain backup without sam.ldb fails the drill" 1 "$rc"
check_eq "drill_dc_ok did not move" "$dc_before" "$(st drill_dc_ok)"
check "but the container part was still done" test "$(st drill_ct_ok)" != "$ok_before"
check "temp folder removed" clean
FAKE_DC=1 FAKE_DC_MANY=1 hsb drill ct small >/dev/null 2>&1; rc=$?
check_eq "a long listing with sam.ldb first is not a false alarm (grep -q closing the pipe)" 0 "$rc"
check "temp folder removed" clean
check_out "drill ct dc1 checks only the domain backup" "Domain backup" env FAKE_DC=1 bash "$SCRIPTS/backup.sh" drill ct dc1

echo "-- state and status"
out=$(hsb --state)
check_out "--state has the container drill" "^drill_ct_name	" echo "$out"
check_out "and the old keys are still there" "^drill_ok	" echo "$out"
check_out "status shows a line" "Container drill" hsb status

echo "-- the age of the restored snapshot"
: > "$HS_STATE_DIR/backup-instances"
out=$(FAKE_AGE=9 hsb drill ct small 2>&1)
check_out "an old snapshot names its date and age" "Snapshot from [0-9-]+ \(9 days old\)" echo "$out"
check_out "and says the container is not in the backup" "no longer in the backup" echo "$out"
check_eq "an old snapshot that restores is still a pass" 0 "$(FAKE_AGE=9 hsb drill ct small >/dev/null 2>&1; echo $?)"
check_eq "the snapshot time is noted for the report" 9 "$(( ($(st drill_ct_ok) - $(st drill_ct_snap)) / 86400 ))"
FAKE_AGE=9 hsb drill ct >/dev/null 2>&1
check_eq "the newest container snapshot is noted" 9 "$(( ($(date +%s) - $(cat "$HS_STATE_DIR/backup-ct-newest")) / 86400 ))"
echo small > "$HS_STATE_DIR/backup-instances"
out=$(FAKE_AGE=9 hsb drill ct small 2>&1)
check_out "a container still in the backup is said so" "still in the backup" echo "$out"
out=$(FAKE_AGE=1 hsb drill ct small 2>&1)
check_out "a fresh snapshot shows its age" "\(1 days old\)" echo "$out"
check "and gets no warning" bash -c "! grep -q 'still in the backup\|no longer in the backup' <<<'$out'"
rm -f "$HS_STATE_DIR/backup-instances"

echo "-- a container that is switched off is not drilled without a name"
echo big > "$HS_STATE_DIR/backup-instances"
: > "$LOG"
hsb drill ct >/dev/null 2>&1
check_eq "only the container in the backup is drilled" big "$(st drill_ct_name)"
check "the one that is off was not restored" bash -c "! grep -q '^restic restore aaa2 ' '$LOG'"
: > "$HS_STATE_DIR/backup-instances"
: > "$LOG"
out=$(hsb drill ct 2>&1); rc=$?
check_eq "no container in the backup: no failure" 0 "$rc"
check_out "and it says there is nothing to restore" "No container is in the backup, nothing to restore" echo "$out"
check "nothing was restored" bash -c "! grep -q '^restic restore ' '$LOG'"
check "a named container may still be drilled" hsb drill ct small
rm -f "$HS_STATE_DIR/backup-instances"

echo "-- the image: ids are unshifted, metadata and the folders the backup leaves out are there"
mkdir -p "$WORK/rf/etc"; echo h > "$WORK/rf/etc/hostname"
python3 "$SCRIPTS/lib/ct-image.py" build "$WORK/rf" "$WORK/img.tar.gz" web
check "metadata.yaml, the files, proc and var/tmp" bash -c "tar -tzf '$WORK/img.tar.gz' | sort | tr '\n' ' ' | grep -q 'metadata.yaml .*rootfs/etc/hostname .*rootfs/proc/ .*rootfs/var/tmp/'"
check_eq "a host id is brought back to the container's" 5 "$(python3 -c "import sys; exec(open(sys.argv[1]).read().split('if __name__')[0]); print(unshift(1000005, 1000000))" "$SCRIPTS/lib/ct-image.py")"
check_eq "an id outside the range is left alone" 7 "$(python3 -c "import sys; exec(open(sys.argv[1]).read().split('if __name__')[0]); print(unshift(7, 1000000))" "$SCRIPTS/lib/ct-image.py")"
check_eq "the newest snapshot per container" "big	aaa1
small	aaa2" "$(printf '[{"id":"a","time":"1","tags":["ct:small"]},{"id":"b","time":"2","tags":["ct:small"]},{"id":"c","time":"1","tags":["ct:big","x"]}]' | python3 "$SCRIPTS/lib/ct-image.py" newest | sed 's/\tb$/\taaa2/; s/\tc$/\taaa1/')"
check_eq "the snapshot time as epoch (Z and offset)" "a	1000000000
b	1000000000" "$(printf '[{"id":"a","time":"2001-09-09T01:46:40Z","tags":["ct:a"]},{"id":"b","time":"2001-09-09T03:46:40.5+02:00","tags":["ct:b"]}]' | python3 "$SCRIPTS/lib/ct-image.py" newest ct --time | cut -f1,3)"

echo "-- a partial container: the drill checks the paths and the dumps, it does not boot"
mkdir -p "$HS_STATE_DIR/backup-rules" "$HS_STATE_DIR/backup-dump"
printf 'include /srv/app
' > "$HS_STATE_DIR/backup-rules/part"
printf '# dump:db
hs-dump db
' > "$HS_STATE_DIR/backup-dump/part"
: > "$LOG"
export FAKE_PARTIAL=1
check "a partial container passes the drill" hsb drill ct part
check_eq "its drill is recorded" part "$(st drill_ct_name)"
check_eq "and marked partial" part "$(st drill_ct_partial)"
check "nothing was booted: no image imported, no instance made or started" bash -c "! grep -q '^incus \(image import\|init\|start\)' '$LOG'"
check "and nothing is left" clean
check_out "the drill says it is partial" "partial backup" hsb drill ct part
check_out "--state carries the new row" "^drill_ct_partial	part" hsb --state
check_out "the report says partial" "partial: paths and dumps" hsb report --dry-run
check_eq "an included path that is not in the backup fails" 1 "$(FAKE_MISSING=1 hsb drill ct part >/dev/null 2>&1; echo $?)"
check "and leaves nothing" clean
check_eq "an included file that came back empty fails" 1 "$(FAKE_EMPTYPATH=1 hsb drill ct part >/dev/null 2>&1; echo $?)"
check_eq "a missing dump fails" 1 "$(FAKE_NODUMP=1 hsb drill ct part >/dev/null 2>&1; echo $?)"
check_out "an empty dump file is said" "dump file came back empty" env FAKE_EMPTYDUMP=1 bash "$SCRIPTS/backup.sh" drill ct part
check_eq "an empty dump file fails" 1 "$(FAKE_EMPTYDUMP=1 hsb drill ct part >/dev/null 2>&1; echo $?)"
check "and leaves nothing" clean

echo "-- restore of a partial container: the recipe again, then the paths"
cat > "$BIN/recipe-stub" <<'FAKE'
#!/usr/bin/env bash
echo "recipe $*" >> "$LOG"
if flock -n -x "$HS_ILOCK_DIR/instance/part" true 2>/dev/null; then echo "recipe part free"; else echo "recipe part locked ${HS_ILOCK_HELD:-}"; fi >> "$FAKEDIR/locks"
[ -z "${FAKE_RECIPE_FAIL:-}" ]
FAKE
chmod +x "$BIN/recipe-stub"
export HS_BACKUP_RECIPE_CMD=$BIN/recipe-stub HS_BACKUP_RESTORE_TARGET=$WORK/live
mkdir -p "$WORK/live"
: > "$LOG"
check_out "the dry run shows the plan and changes nothing" "run the recipe part again" hsb restore ct part --dry-run
check "no recipe, no restore in a dry run" bash -c "! grep -q '^recipe\|^restic restore' '$LOG'"
check_eq "without the typed name nothing happens" 1 "$(echo wrong | hsb restore ct part >/dev/null 2>&1; echo $?)"
check "and nothing ran" bash -c "! grep -q '^recipe\|^restic restore' '$LOG'"
check "with the typed name it restores" bash -c "echo part | HS_BACKUP_NO_MOUNT=1 bash '$SCRIPTS/backup.sh' restore ct part"
rl=$(grep -n '^recipe part$' "$LOG" | head -n1 | cut -d: -f1); sl=$(grep -n '^restic restore ppp1 ' "$LOG" | head -n1 | cut -d: -f1)
check "the recipe ran first, then the paths" test -n "$rl" -a -n "$sl" -a "${rl:-9}" -lt "${sl:-0}"
check "the app was stopped between them and started after" bash -c "grep -n '^incus \(stop\|start\) part' '$LOG' | cut -d: -f2 | tr '
' ' ' | grep -q 'incus stop part incus start part'"
check "the included path is back" test -s "$WORK/live$HS_INCUS_ROOT/part/rootfs/srv/app/conf"
check "the dump is back" test -s "$WORK/live$HS_INCUS_ROOT/part/rootfs/var/backups/hs/db.sql"
: > "$LOG"
check "--yes skips the typed name" hsb restore ct part --recipe part --yes
: > "$LOG"
hsb restore ct part --recipe other --yes >/dev/null 2>&1
check "another app name runs its recipe for this container" grep -q '^recipe other --name part$' "$LOG"
: > "$LOG"
check_eq "a failing recipe stops before anything is put back" 1 "$(FAKE_RECIPE_FAIL=1 hsb restore ct part --yes >/dev/null 2>&1; echo $?)"
check "no restore ran" bash -c "! grep -q '^restic restore' '$LOG'"
rm -rf "$WORK/live"; mkdir -p "$WORK/live"
check_eq "a path that did not come back fails the restore" 1 "$(FAKE_MISSING=1 hsb restore ct part --yes >/dev/null 2>&1; echo $?)"
echo "-- the lock of the instance: a restore holds it from the recipe to the start"
: > "$LOG"; : > "$FAKEDIR/locks"
check "restore ct with a free instance" hsb restore ct part --yes
check "the recipe ran under the lock and inherited it" grep -q '^recipe part locked .*part:' "$FAKEDIR/locks"
check "so did the stop" grep -qx 'stop part locked' "$FAKEDIR/locks"
check "and the start" grep -qx 'start part locked' "$FAKEDIR/locks"
holder 'ilock_hold part'
: > "$LOG"
out=$(hsb restore ct part --yes 2>&1); rc=$?
check_eq "a held instance: the restore of a person is refused" 1 "$rc"
check_out "with the code" "instance.busy" echo "$out"
check_out "and it names the holder" "'part' is being changed by holder.sh" echo "$out"
check "nothing ran: no recipe, no restore, no stop or start" bash -c "! grep -q '^recipe\|^restic restore\|^incus \(stop\|start\)' '$LOG'"
check "a dry run takes no lock" hsb restore ct part --dry-run
release
echo "-- a recipe holds the instance, also while it waits at a question: the restore is refused and names the install"
hold_recipe part
: > "$LOG"
out=$(hsb restore ct part --yes 2>&1); rc=$?
check_eq "a recipe holds: the restore is refused" 1 "$rc"
check_match "a recipe holds: names the install" "$HOLDER_BUSY" "$out"
check_eq "a recipe holds: no recipe, no restore, no stop or start" "0" "$(grep -cE '^(recipe|restic restore|incus (stop|start))' "$LOG" || true)"
release_instance
holder 'ilock_all_hold'
check_eq "while all instances are held (an update), it is refused too" 1 "$(hsb restore ct part --yes >/dev/null 2>&1; echo $?)"
release
unset FAKE_PARTIAL
check_out "a container without a partial backup is told so" "no partial backup" hsb restore ct small --yes
unset HS_BACKUP_RECIPE_CMD HS_BACKUP_RESTORE_TARGET

echo "-- the lock of the drill instance"
: > "$FAKEDIR/instances"; : > "$FAKEDIR/locks"; rm -f "$HS_STATE_DIR/backup-instances"
check "a drill with free instances" hsb drill ct small
check "init, start and delete ran under the lock" bash -c "grep -qx 'init hs-drill-small locked' '$FAKEDIR/locks' && grep -qx 'start hs-drill-small locked' '$FAKEDIR/locks' && grep -qx 'delete hs-drill-small locked' '$FAKEDIR/locks' && ! grep -q ' free' '$FAKEDIR/locks'"
holder 'ilock_hold hs-drill-small'
echo hs-drill-small > "$FAKEDIR/instances"   # the instance of the run that holds the lock
tries=$(cat "$HS_STATE_DIR/backup-drill-ct"); : > "$LOG"
out=$(hsb drill ct small 2>&1); rc=$?
check_eq "a held drill instance: a second drill of a person is refused" 1 "$rc"
check_out "with the code and the holder" "'hs-drill-small' is being changed by holder.sh" echo "$out"
check "nothing was changed or restored" bash -c "! grep -q '^restic restore\|^incus \(delete\|init\|start\|image\)' '$LOG'"
check "its instance is still there" grep -qx hs-drill-small "$FAKEDIR/instances"
check_eq "and no try was recorded" "$tries" "$(cat "$HS_STATE_DIR/backup-drill-ct")"
: > "$LOG"
: > "$HS_LOCK_ADMIN"
out=$(HS_CALLER=timer hsb drill ct small 2>&1); rc=$?
check_eq "the timer during a pool change ends quietly" 0 "$rc"
check "and changed nothing" bash -c "! grep -q '^restic restore\|^incus \(delete\|init\|start\|image\)' '$LOG'"
rm -f "$HS_LOCK_ADMIN"
: > "$LOG"
HS_CALLER=timer bash "$SCRIPTS/backup.sh" drill ct small >"$WORK/timer.out" 2>&1 &
pid=$!
sleep 3
check "the timer waits for the holder" bash -c "kill -0 $pid && ! grep -q '^restic restore' '$LOG'"
release
wait "$pid"; rc=$?
check_eq "and drills when it is free" 0 "$rc"
check "nothing is left behind" clean
hold_recipe hs-drill-small
: > "$LOG"
out=$(hsb drill ct small 2>&1); rc=$?
check_eq "a recipe holds the drill instance: the drill is refused" 1 "$rc"
check_match "a recipe holds the drill instance: names the install" "$HOLDER_BUSY" "$out"
check_eq "a recipe holds the drill instance: nothing was changed or restored" "0" "$(grep -cE '^(restic restore|incus (delete|init|start|image))' "$LOG" || true)"
release_instance
holder 'ilock_hold hs-drill-big'
printf 'hs-drill-big
hs-drill-old
' > "$FAKEDIR/instances"
check "a drill beside another running drill passes" hsb drill ct small
check_eq "the leftover goes, the instance of the running drill stays" hs-drill-big "$(cat "$FAKEDIR/instances")"
release
: > "$FAKEDIR/instances"

finish

#!/usr/bin/env bash
# Volumes attached to an instance in the backup (#1408): `hs backup now` runs `hobnix backup-volumes run`, which reads an Incus snapshot,
# mounts it read only and lets restic save it with the tags volume and volume:<pool>:<volume>. Fakes on the PATH stand in for incus,
# mount, umount, restic (no root, no real disk). The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; without one the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_LOG HS_CALLER
export HS_LANG=en HS_PLAIN=1
BIN=$WORK/bin; ST=$WORK/state; FIX=$WORK/fix
mkdir -p "$WORK/incus/ct1/rootfs/etc" "$BIN" "$ST" "$WORK/mnt/restic" "$WORK/bulk" "$FIX" "$WORK/vmnt"
: > "$WORK/mnt/restic/config"; echo pw > "$ST/restic-password"
snapdir=$WORK/pools/default/custom-snapshots/default_data/hs-backup
mkdir -p "$snapdir"; echo "volume content" > "$snapdir/hello.txt"

# the Incus answers: one file per path ("/", "?" and "=" become "_")
put() { printf '%s' "$2" > "$FIX/$(printf '%s' "$1" | tr '/?=' '___')"; }
put /1.0/storage-pools '["/1.0/storage-pools/default"]'
put /1.0/storage-pools/default '{"driver":"dir","config":{}}'
both='[{"name":"data","content_type":"filesystem","used_by":["/1.0/instances/ct1"]},{"name":"blk","content_type":"block","used_by":["/1.0/instances/ct1"]}]'
put '/1.0/storage-pools/default/volumes/custom?recursion=1' "$both"

cat > "$BIN/incus" <<'F'
#!/bin/sh
echo "incus $*" >> "$FAKE_LOG"
case "$1" in
  info) exit 1 ;;
  query)
    case "$2" in
      /1.0/instances/ct1?recursion=1) echo '{"state":{"disk":{"root":{"usage":1000}}}}' ;;
      /1.0/instances/ct1) echo '{"type":"container","status":"Running"}' ;;
      *) f="$FIX/$(printf '%s' "$2" | tr '/?=' '___')"
         if [ -f "$f" ]; then cat "$f"; else case "$2" in */snapshots) echo '[]' ;; *) exit 1 ;; esac; fi ;;
    esac ;;
  storage) case "$3" in
             snapshot) echo "$4 $5 $6" >> "$FAKE_SNAPS_LOG" ;;   # create|delete <pool> <volume>
             create) [ ! -e "$WORK_POOLS/$4/custom/default_$5" ] || exit 1; mkdir -p "$WORK_POOLS/$4/custom/default_$5" ;;   # volume create <pool> <volume>
             delete) rm -rf "${WORK_POOLS:?}/$4/custom/default_$5" ;;
           esac ;;
esac
exit 0
F
cat > "$BIN/mount" <<'F'
#!/bin/sh
# mount -o bind,ro <source> <dir>: the folder is copied, and the mount is noted
for a in "$@"; do last=$a; src=$prev; prev=$a; done
echo "mount $*" >> "$FAKE_LOG"
cp -r "$src/." "$last/" && echo "$last" >> "$WORK_MOUNTS"
F
cat > "$BIN/umount" <<'F'
#!/bin/sh
echo "umount $*" >> "$FAKE_LOG"
rm -rf "${1:?}"/* && grep -vx "$1" "$WORK_MOUNTS" > "$WORK_MOUNTS.new"; mv "$WORK_MOUNTS.new" "$WORK_MOUNTS"; exit 0
F
cat > "$BIN/restic" <<'F'
#!/bin/sh
# restic -r <repo> --password-file <f> <cmd> ...
shift 4
echo "restic $*" >> "$FAKE_LOG"
case "$1" in
  backup)
    for a in "$@"; do last=$a; done
    case "$last" in
      "$WORK_VMNT"/*)
        FAKE_RESTIC_FAIL=$(cat "$WORK_RESTIC_FAIL" 2>/dev/null || true)
        if [ -n "${FAKE_RESTIC_FAIL:-}" ] && [ "${last#*"$FAKE_RESTIC_FAIL"}" != "$last" ]; then exit 1; fi
        for f in "$last"/*; do [ -e "$f" ] && echo "backed-up-file: ${f##*/} $(cat "$f")" >> "$FAKE_LOG"; done ;;
    esac ;;
  snapshots) if [ -f "$WORK_SNAPSHOTS" ]; then cat "$WORK_SNAPSHOTS"; else echo '[]'; fi ;;
  restore)   # restore <id>:<folder> --target <dir>
    last=; for a in "$@"; do [ "$prev" = --target ] && last=$a; prev=$a; done
    [ ! -f "$WORK_RESTORE_FAIL" ] || exit 1
    [ -d "$WORK_RESTORE_SRC" ] && cp -r "$WORK_RESTORE_SRC/." "$last/" ;;
esac
exit 0
F
if ! have jq; then
  cat > "$BIN/jq" <<'J'
#!/usr/bin/env python3
import json, sys
args = [a for a in sys.argv[1:] if a != "-r"]
expr = args[0].strip()
try:
    data = json.load(sys.stdin)
except ValueError:
    sys.exit(0)
if expr == "length":
    print(len(data)); sys.exit(0)
default = None
if "//" in expr:
    expr, d = [x.strip() for x in expr.split("//", 1)]
    default = "" if d == "empty" else d
for k in [k for k in expr.split(".") if k]:
    data = data.get(k) if isinstance(data, dict) else None
if data is None:
    data = default
if data is not None and data != "":
    print(data)
J
  chmod +x "$BIN/jq"
fi
have flock || printf '#!/bin/sh\nexit 0\n' > "$BIN/flock"
chmod +x "$BIN"/*
export FAKE_LOG=$WORK/log FAKE_SNAPS_LOG=$WORK/snaps FIX WORK_MOUNTS=$WORK/mounts WORK_VMNT=$WORK/vmnt WORK_RESTIC_FAIL=$WORK/restic-fail
export WORK_POOLS=$WORK/pools WORK_SNAPSHOTS=$WORK/snapshots.json WORK_RESTORE_SRC=$WORK/restore-src WORK_RESTORE_FAIL=$WORK/restore-fail
# the program runner clears the environment, so the fakes read their paths from a file
printf '%s=%s\n' FAKE_LOG "$FAKE_LOG" FAKE_SNAPS_LOG "$FAKE_SNAPS_LOG" FIX "$FIX" WORK_MOUNTS "$WORK_MOUNTS" \
  WORK_VMNT "$WORK_VMNT" WORK_RESTIC_FAIL "$WORK_RESTIC_FAIL" WORK_POOLS "$WORK_POOLS" WORK_SNAPSHOTS "$WORK_SNAPSHOTS" \
  WORK_RESTORE_SRC "$WORK_RESTORE_SRC" WORK_RESTORE_FAIL "$WORK_RESTORE_FAIL" > "$BIN/fake.env"
for fake in incus mount umount restic; do sed -i "1a . '$BIN/fake.env'" "$BIN/$fake"; done
: > "$WORK_MOUNTS"; : > "$FAKE_SNAPS_LOG"
export PATH="$BIN:$PATH" HS_STATE_DIR=$ST HS_BACKUP_MOUNT=$WORK/mnt HS_BACKUP_REPO=$WORK/mnt/restic HS_BACKUP_NO_MOUNT=1 HS_BULK=$WORK/bulk
export HS_BACKUP_CACHE=$WORK/cache HS_BACKUP_HOST_FILES="" HS_INCUS_ROOT=$WORK/incus HS_DISKS_ROOT=$WORK/disks
export HS_BACKUP_VOLUME_MOUNT=$WORK/vmnt HS_INCUS=$BIN/incus HS_INCUS_POOLS_DIR=$WORK/pools HOBNIX_BIN=$bin
hsb() { bash "$SCRIPTS/backup.sh" "$@"; }
vols() { bash "$SCRIPTS/backup-volumes.sh" "$@"; }
resticlog() { grep '^restic backup' "$FAKE_LOG" | grep -- '--tag volume ' || true; }

echo "-- the nightly run"
echo ct1 > "$ST/backup-instances"
: > "$FAKE_LOG"
if hsb now >"$WORK/now.out" 2>&1; then pass "backup now succeeds"; else fail "backup now succeeds: $(tail -n 14 "$WORK/now.out" | tr '\n' ' ')"; fi
vcall=$(resticlog)
check_match "restic got both volume tags" "volume --tag volume:default:data" "$vcall"
check_match "restic read the mount folder" "$WORK/vmnt/default/data\$" "$vcall"
check_match "the file of the volume was in the folder" "backed-up-file: hello.txt volume content" "$(cat "$FAKE_LOG")"
check_eq "no ct: tag on the volume call" "" "$(grep -o 'ct:' <<<"$vcall" || true)"
check_eq "the snapshot is made, then deleted" "create default data;delete default data" "$(tr '\n' ';' < "$FAKE_SNAPS_LOG" | sed 's/;$//')"
check_eq "nothing stays mounted" "" "$(cat "$WORK_MOUNTS")"
check_eq "the mount folder is empty again" "" "$(ls -A "$WORK/vmnt/default/data")"
check_eq "backup.state says ok" "ok" "$(sed -n 's/^status=//p' "$ST/backup.state")"
check_match "the container is still backed up by ct:ct1" "tag ct:ct1" "$(grep '^restic backup' "$FAKE_LOG")"

echo "-- status and the sys lines"
check_out "status: the file volume is in" "default/data +in the backup" hsb status
check_out "status: the block volume is not covered" "default/blk +not covered" hsb status
check_out "hs backup volumes shows the same" "default/data +in the backup" vols status
lines=$("$bin" backup-volumes list)
check_eq "list: one line per volume" "2" "$(wc -l <<<"$lines" | tr -d ' ')"
check_eq "list: seven non-empty fields on every line" "" "$(awk -F'\t' 'NF != 7 { print "bad: " $0 } { for (i = 1; i <= NF; i++) if ($i == "") print "empty: " $0 }' <<<"$lines")"
check_match "list: the file volume" "^default/data	in	attached	ct1	filesystem	[0-9]+	ok\$" "$lines"
check_match "list: the block volume" "^default/blk	not-covered	block	ct1	block	-	-\$" "$lines"

echo "-- leaving a volume out"
check_out "off says so" "left out of the backup" vols default/data off
: > "$FAKE_LOG"
check "backup now succeeds without it" hsb now
check_eq "no restic call for the volume" "" "$(resticlog)"
check_out "status: left out" "default/data +left out" hsb status
check_out "on says so" "included in the backup" vols default/data on
: > "$FAKE_LOG"
hsb now >/dev/null 2>&1
check_match "it is backed up again" "volume:default:data" "$(resticlog)"
check_out "a volume that does not exist" "No volume called default/nope" vols default/nope on
check_out "a bad name is refused" "volume is written" vols 'a/b/c' off

echo "-- restic fails for the volume"
: > "$FAKE_LOG"
echo default/data > "$WORK_RESTIC_FAIL"
check "backup now exits non-zero" bash -c '! bash "$0" now >"$1" 2>&1' "$SCRIPTS/backup.sh" "$WORK/now.out"
check_eq "backup.state says failed" "failed" "$(sed -n 's/^status=//p' "$ST/backup.state")"
check_match "the output names the volume" "default/data: restic failed" "$(cat "$WORK/now.out")"
check_eq "nothing stays mounted" "" "$(cat "$WORK_MOUNTS")"
rm -f "$WORK_RESTIC_FAIL"

echo "-- the volume is gone"
put '/1.0/storage-pools/default/volumes/custom?recursion=1' '[{"name":"blk","content_type":"block","used_by":["/1.0/instances/ct1"]}]'
check "backup now exits non-zero" bash -c '! bash "$0" now >"$1" 2>&1' "$SCRIPTS/backup.sh" "$WORK/now.out"
check_match "the output names it gone" "default/data: the volume is gone" "$(cat "$WORK/now.out")"
check_out "status: missing" "default/data +missing" hsb status
vols default/data off >/dev/null 2>&1
check "switching it off makes the run green" hsb now

echo "-- restore into a new volume"
mkdir -p "$WORK_RESTORE_SRC"; echo "old data" > "$WORK_RESTORE_SRC/hello.txt"
cat > "$WORK_SNAPSHOTS" <<J
[{"id":"aaaa1111bbbb2222","time":"2026-12-10T04:00:00Z","paths":["$WORK/vmnt/default/data"],"tags":["volume","volume:default:data"]},
 {"id":"cccc3333dddd4444","time":"2026-12-12T04:00:00Z","paths":["$WORK/vmnt/default/data"],"tags":["volume","volume:default:data"]},
 {"id":"eeee5555ffff6666","time":"2026-12-13T04:00:00Z","paths":["/x"],"tags":["ct:ct1"]}]
J
put '/1.0/storage-pools/default/volumes/custom?recursion=1' "$both"
newdir=$WORK/pools/default/custom/default_data-new
: > "$FAKE_LOG"
check_out "a wrong name refuses" "cancelled" bash -c 'echo wrong | bash "$0" volume default/data restore --as data-new' "$SCRIPTS/backup.sh"
check_eq "nothing was made" "" "$(grep 'volume create' "$FAKE_LOG" || true)"
check_eq "the new volume does not exist" "no" "$([ -e "$newdir" ] && echo yes || echo no)"
out=$(echo data-new | hsb volume default/data restore --as data-new 2>&1) && pass "the typed name restores" || fail "the typed name restores: $out"
check_match "the plan names the new volume" "default/data-new" "$out"
check_match "the plan names the newest snapshot, not the ct: one" "cccc3333" "$out"
check_match "the owners note" "File owners are kept as numbers" "$out"
check_match "it says how to attach" "storage add fast data-new" "$out"
check_eq "the file is in the new volume" "old data" "$(cat "$newdir/hello.txt" 2>/dev/null || true)"
check_match "restic got snapshot:folder and a target" "restic restore cccc3333dddd4444:$WORK/vmnt/default/data --target $newdir" "$(cat "$FAKE_LOG")"
check_eq "the original volume is untouched" "" "$(ls -A "$WORK/pools/default/custom/default_data" 2>/dev/null || true)"
check_out "an existing volume is refused" "exists already" bash -c 'bash "$0" volume default/data restore --as data --yes 2>&1; true' "$SCRIPTS/backup.sh"
: > "$FAKE_LOG"
check_out "an older snapshot by id" "aaaa1111" bash -c 'bash "$0" volume default/data restore aaaa1111 --as data-old --yes 2>&1' "$SCRIPTS/backup.sh"
touch "$WORK_RESTORE_FAIL"
check_out "a failed restore names the step" "failed at the step \"restore\"" bash -c 'bash "$0" volume default/data restore --as data-bad --yes 2>&1; true' "$SCRIPTS/backup.sh"
check_eq "the partial volume is removed again" "no" "$([ -e "$WORK/pools/default/custom/default_data-bad" ] && echo yes || echo no)"
rm -f "$WORK_RESTORE_FAIL"
check_out "an unknown snapshot word is refused" "latest or an id" bash -c 'bash "$0" volume default/data restore zz --yes 2>&1; true' "$SCRIPTS/backup.sh"

echo "-- no hobnix program"
check "backup now fails, not silent" bash -c '! HOBNIX_BIN=/nonexistent/hobnix bash "$0" now >"$1" 2>&1' "$SCRIPTS/backup.sh" "$WORK/now.out"
check_match "and says why" "hobnix program is missing" "$(cat "$WORK/now.out")"

finish

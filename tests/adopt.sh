#!/usr/bin/env bash
# hs pool bulk add --role adopt: disks that already hold files keep them (ext4, xfs, btrfs).
set -uo pipefail
. "$(dirname "$0")/lib.sh"
. "$(dirname "$0")/lib-unraid.sh"
need_root
mkdir -p /etc/hs
echo snapraid > /etc/hs/bulk-type
export HS_TEST_LOOP=1 HS_ADOPT_SKIP_MERGE=1 HS_PLAIN=1 HS_STATE_DIR=$WORK/state
export HS_LOCK=$WORK/lock HS_LOCK_ADMIN=$WORK/admin HS_BULK_PAUSE=$WORK/paused HS_DETACHED_DIR=$WORK/detached HS_RECOVER_DIR=$WORK/recovering
export SCRIPTS
mkdir -p "$HS_DETACHED_DIR" "$HS_RECOVER_DIR"
export HS_SNAPRAID_MEMBERS=$WORK/members   # the list of the members of the array (not the one of this machine); empty until a case needs it
pool() { bash "$SCRIPTS/manage-pool.sh" "$@"; }

# a disk the way Unraid leaves it: share folders in the root, a hidden folder, a loose file
make_disk() {   # make_disk <name> <fs>
  local dev m="$WORK/m-$1"
  dev=$(mkloop "$1" 300M)
  case "$2" in xfs) mkfs.xfs -q -f "$dev" ;; btrfs) mkfs.btrfs -q -f "$dev" ;; *) mkfs.ext4 -q -F "$dev" ;; esac >/dev/null 2>&1
  mkdir -p "$m"; mount "$dev" "$m"
  mkdir -p "$m/Media/Movies" "$m/Backups" "$m/.Recycle.Bin"
  echo "film-$1" > "$m/Media/Movies/a.mkv"; echo "bk-$1" > "$m/Backups/b.zip"
  echo trash > "$m/.Recycle.Bin/r"; echo loose > "$m/loosefile"
  umount "$m"
}

next=0
for fs in ext4 xfs btrfs; do
  echo "-- $fs"
  if ! fs_works "$fs"; then skip "$fs is not available on this machine"; continue; fi
  next=$((next + 1)); name="$fs$next"
  make_disk "$name" "$fs"
  mp="/mnt/bulk/data-$(printf '%02d' "$next")"
  rm -rf "/mnt/bulk/data-0$next" 2>/dev/null
  out=$(pool bulk --role adopt --disks "ata-TEST_$name" --dry-run 2>&1 || true)
  check_out "$fs: the dry run lists the folders" "Media" echo "$out"
  dev=$(readlink -f "/dev/disk/by-id/ata-TEST_$name")
  case "$(blkid -s LABEL -o value "$dev" 2>/dev/null)" in bulk-*) fail "$fs: the dry run changes nothing" ;; *) pass "$fs: the dry run changes nothing" ;; esac
  echo bulk | pool bulk --role adopt --disks "ata-TEST_$name" >"$WORK/adopt-$name.log" 2>&1
  check "$fs: adopting succeeds" test -d "$mp/shares"
  label=$(blkid -s LABEL -o value "$(findmnt -no SOURCE "$mp" 2>/dev/null)" 2>/dev/null)
  check_eq "$fs: the label is bulk-data-$(printf '%02d' "$next")" "bulk-data-$(printf '%02d' "$next")" "$label"
  media=$(find "$mp/shares" -maxdepth 1 -name '*media*' -o -maxdepth 1 -name 'Media' | head -1)
  check_eq "$fs: the file is intact in its share" "film-$name" "$(cat "$media/Movies/a.mkv" 2>/dev/null)"
  check "$fs: the hidden folder stays" test -f "$mp/.Recycle.Bin/r"
  check "$fs: the loose file stays" test -f "$mp/loosefile"
  check "$fs: nothing is left of Media in the root" test ! -e "$mp/Media"
done

# ── With a spare disk (D9, step 8): the parity is built before an adopted disk is written to ──
# The sync is a fake that looks at the disks at the moment it runs: what it sees is what a real sync would see.
echo "-- adopting with a spare disk: no write to a data disk until the parity is synced"
export HS_ADOPTING_DIR=$WORK/adopting
cat > "$WORK/fake-sync.sh" <<'FAKE'
#!/usr/bin/env bash
d=$(readlink -f /dev/disk/by-id/ata-TEST_spd$FAKE_N)
md5sum < "$d" > "$FAKE_OUT/sum"
blkid -s LABEL -o value "$d" > "$FAKE_OUT/label" 2>/dev/null
ls "$HS_ADOPTING_DIR" > "$FAKE_OUT/records" 2>/dev/null
blkid -s LABEL -o value /dev/disk/by-id/ata-TEST_sps$FAKE_N > "$FAKE_OUT/spare" 2>/dev/null
[ -e "$HS_LOCK_ADMIN" ] && echo marker > "$FAKE_OUT/marker"
bash -c '. "$1/lib/bulklock.sh"; bulk_held' _ "$SCRIPTS" && echo held > "$FAKE_OUT/held"
[ -n "${FAKE_SYNC_SKIP:-}" ] || [ "${FAKE_SYNC_RC:-0}" != 0 ] || [ -z "${HS_SYNC_DONE:-}" ] || printf 'synced
' > "$HS_SYNC_DONE"   # a skip exits 0 and leaves it empty, like bulk-sync.sh
exit "${FAKE_SYNC_RC:-0}"
FAKE
chmod +x "$WORK/fake-sync.sh"
devsum() { md5sum < "$(readlink -f "/dev/disk/by-id/ata-TEST_$1")"; }
for n in 1 2; do
  # the spare of the run before is a parity disk now: wipe it, so that the array has none again
  for p in 1 2; do [ -e "/dev/disk/by-id/ata-TEST_sps$p" ] && wipefs -a -q "/dev/disk/by-id/ata-TEST_sps$p"; done
  make_disk "spd$n" ext4; mkloop "sps$n" 400M >/dev/null
  export FAKE_N=$n FAKE_OUT=$WORK/fake$n; mkdir -p "$FAKE_OUT"
  before=$(devsum "spd$n")
  out=$(HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks "ata-TEST_spd$n" --spare "ata-TEST_sps$n" --dry-run 2>&1 || true)
  check_out "n=$n: the plan states the order" "only after the sync has finished" echo "$out"
  check_eq "n=$n: the dry run wrote nothing to either disk" "$before" "$(devsum "spd$n")"
  check_eq "n=$n: the dry run left the spare alone" "" "$(blkid -s LABEL -o value "/dev/disk/by-id/ata-TEST_sps$n" 2>/dev/null)"
  if [ "$n" = 1 ]; then
    echo "ata-TEST_sps$n" | HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks "ata-TEST_spd$n" --spare "ata-TEST_sps$n" >"$WORK/spare$n.log" 2>&1
    check_eq "n=$n: at sync time the data disk was byte for byte untouched" "$before" "$(cat "$FAKE_OUT/sum" 2>/dev/null)"
    check_eq "n=$n: at sync time it had no label" "" "$(cat "$FAKE_OUT/label" 2>/dev/null)"
    check_eq "n=$n: at sync time its record existed" "1" "$(wc -l < "$FAKE_OUT/records" 2>/dev/null | tr -d ' ')"
    check_eq "n=$n: at sync time the spare was already the parity disk" "bulk-parity-1" "$(cat "$FAKE_OUT/spare" 2>/dev/null)"
    case "$(blkid -s LABEL -o value "$(readlink -f "/dev/disk/by-id/ata-TEST_spd$n")" 2>/dev/null)" in bulk-data-*) pass "n=$n: after the sync the label is written" ;; *) fail "n=$n: no label after the sync ($(tail -n 3 "$WORK/spare$n.log" | tr '
' ' '))" ;; esac
    check_eq "n=$n: the record is gone after the label" "0" "$(ls "$HS_ADOPTING_DIR" 2>/dev/null | wc -l | tr -d ' ')"
    check_eq "n=$n: the sync ran under the lock of the takeover" "held" "$(cat "$FAKE_OUT/held" 2>/dev/null)"
    check_eq "n=$n: at sync time the admin marker was there (timer jobs skip)" "marker" "$(cat "$FAKE_OUT/marker" 2>/dev/null)"
    check "n=$n: after the run the admin marker is gone" test ! -e "$HS_LOCK_ADMIN"
    check "n=$n: after the run the lock is free" flock -n "$HS_LOCK" true
  else
    # a sync that fails: nothing may have been written to the data disk, the record keeps it read-only
    if echo "ata-TEST_sps$n" | FAKE_SYNC_RC=1 HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks "ata-TEST_spd$n" --spare "ata-TEST_sps$n" >"$WORK/spare$n.log" 2>&1; then fail "n=$n: a failed sync must stop the command"; else pass "n=$n: a failed sync stops the command"; fi
    check_eq "n=$n: no write to the data disk after a failed sync" "$before" "$(devsum "spd$n")"
    check_eq "n=$n: no label after a failed sync" "" "$(blkid -s LABEL -o value "$(readlink -f "/dev/disk/by-id/ata-TEST_spd$n")" 2>/dev/null)"
    check_eq "n=$n: the record stays" "1" "$(ls "$HS_ADOPTING_DIR" 2>/dev/null | wc -l | tr -d ' ')"
    rm -f "$HS_ADOPTING_DIR"/*
  fi
done
echo "n=3 spare smaller than the data disk"
wipefs -a -q /dev/disk/by-id/ata-TEST_sps2
make_disk spd3 ext4; mkloop sps3 100M >/dev/null
out=$(pool bulk --role adopt --disks ata-TEST_spd3 --spare ata-TEST_sps3 --dry-run 2>&1 || true)
check_out "a spare smaller than the data disk is refused" "smaller than the largest data disk" echo "$out"
out=$(pool bulk --role adopt --disks ata-TEST_spd3 --dry-run 2>&1 || true)
check_out "no spare: the unprotected window is stated" "data is NOT protected" echo "$out"

# ── A skipped sync exits 0 (#1479): it must not count as a finished one ──
wipe_spares() { local p; for p in 1 2 3 4 5 6 7 8 9 10; do [ ! -e "/dev/disk/by-id/ata-TEST_sps$p" ] || wipefs -a -q "/dev/disk/by-id/ata-TEST_sps$p"; done; udevadm settle 2>/dev/null || true; }
echo "-- n=4: a sync that is skipped (exit 0) stops the command before any label"
wipe_spares
make_disk spd4 ext4; mkloop sps4 400M >/dev/null
export FAKE_N=4 FAKE_OUT=$WORK/fake4; mkdir -p "$FAKE_OUT"
before=$(devsum spd4)
if echo ata-TEST_sps4 | FAKE_SYNC_SKIP=1 HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks ata-TEST_spd4 --spare ata-TEST_sps4 >"$WORK/spare4.log" 2>&1; then fail "n=4: a skipped sync must stop the command"; else pass "n=4: a skipped sync stops the command"; fi
check "n=4: the sync stand-in was reached" test -e "$FAKE_OUT/sum"
check_eq "n=4: no write to the data disk after a skipped sync" "$before" "$(devsum spd4)"
check_eq "n=4: no label after a skipped sync" "" "$(blkid -s LABEL -o value "$(readlink -f /dev/disk/by-id/ata-TEST_spd4)" 2>/dev/null)"
check_eq "n=4: the record stays" "1" "$(ls "$HS_ADOPTING_DIR" 2>/dev/null | wc -l | tr -d ' ')"
check "n=4: the admin marker is gone" test ! -e "$HS_LOCK_ADMIN"
check "n=4: the lock is free" flock -n "$HS_LOCK" true
rm -f "$HS_ADOPTING_DIR"/*

echo "-- n=5: when the sync would be skipped the spare disk is not erased"
wipe_spares
make_disk spd5 ext4; mkloop sps5 400M >/dev/null
export FAKE_N=5 FAKE_OUT=$WORK/fake5; mkdir -p "$FAKE_OUT"
before=$(devsum spd5); spare_before=$(devsum sps5)
for mark in "$HS_BULK_PAUSE" "$HS_DETACHED_DIR/data-09" "$HS_RECOVER_DIR/data-09"; do
  what=${mark#"$WORK/"}
  : > "$mark"
  out=$(HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks ata-TEST_spd5 --spare ata-TEST_sps5 --dry-run 2>&1 || true)
  check_out "n=5 $what: the dry run refuses" "Not possible now" echo "$out"
  if echo ata-TEST_sps5 | HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks ata-TEST_spd5 --spare ata-TEST_sps5 >"$WORK/spare5.log" 2>&1; then fail "n=5 $what: the run must be refused"; else pass "n=5 $what: the run is refused"; fi
  check_eq "n=5 $what: the spare has no label" "" "$(blkid -s LABEL -o value /dev/disk/by-id/ata-TEST_sps5 2>/dev/null)"
  check_eq "n=5 $what: the spare is byte for byte unchanged" "$spare_before" "$(devsum sps5)"
  check_eq "n=5 $what: the data disk is unchanged" "$before" "$(devsum spd5)"
  check_eq "n=5 $what: nothing is recorded" "0" "$(ls "$HS_ADOPTING_DIR" 2>/dev/null | wc -l | tr -d ' ')"
  rm -f "$mark"
done

echo "-- n=6: a blocker that appears after the plan, while the name is typed: the check under the lock refuses"
wipe_spares
make_disk spd6 ext4; mkloop sps6 400M >/dev/null
export FAKE_N=6 FAKE_OUT=$WORK/fake6; mkdir -p "$FAKE_OUT"
before=$(devsum spd6); spare_before=$(devsum sps6)
for late in pause member; do
  wipe_spares
  mkfifo "$WORK/answer6"
  HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks ata-TEST_spd6 --spare ata-TEST_sps6 <"$WORK/answer6" >"$WORK/spare6.log" 2>&1 &
  job=$!
  exec 7>"$WORK/answer6"
  for _ in $(seq 600); do   # until the plan is through and the command waits for the name
    if grep -q "The spare disk is erased\." "$WORK/spare6.log" || ! kill -0 "$job" 2>/dev/null; then break; fi
    sleep 0.1
  done
  check "n=6 $late: the plan passed" grep -q "The spare disk is erased\." "$WORK/spare6.log"
  case $late in pause) : > "$HS_BULK_PAUSE" ;; member) echo bulk-data-09 > "$HS_SNAPRAID_MEMBERS" ;; esac
  echo ata-TEST_sps6 >&7
  exec 7>&-
  if wait "$job"; then fail "n=6 $late: the run must be refused"; else pass "n=6 $late: the run is refused"; fi
  check_out "n=6 $late: refused by the check after the confirmation" "Not possible now: .*Nothing was changed" cat "$WORK/spare6.log"
  check_eq "n=6 $late: the spare has no label" "" "$(blkid -s LABEL -o value /dev/disk/by-id/ata-TEST_sps6 2>/dev/null)"
  check_eq "n=6 $late: the spare is byte for byte unchanged" "$spare_before" "$(devsum sps6)"
  check_eq "n=6 $late: the data disk is unchanged" "$before" "$(devsum spd6)"
  check_eq "n=6 $late: nothing is recorded" "0" "$(ls "$HS_ADOPTING_DIR" 2>/dev/null | wc -l | tr -d ' ')"
  check "n=6 $late: the admin marker is gone" test ! -e "$HS_LOCK_ADMIN"
  check "n=6 $late: the lock is free" flock -n "$HS_LOCK" true
  rm -f "$HS_BULK_PAUSE" "$HS_SNAPRAID_MEMBERS" "$WORK/answer6" "$HS_ADOPTING_DIR"/*
done

echo "-- n=8: a data member of the array that is not mounted: refused before the spare is erased"
wipe_spares
make_disk spd8 ext4; mkloop sps8 400M >/dev/null
export FAKE_N=8 FAKE_OUT=$WORK/fake8; mkdir -p "$FAKE_OUT"
before=$(devsum spd8); spare_before=$(devsum sps8)
echo bulk-data-09 > "$HS_SNAPRAID_MEMBERS"
out=$(HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks ata-TEST_spd8 --spare ata-TEST_sps8 --dry-run 2>&1 || true)
check_out "n=8: the dry run refuses and names the member" "Not possible now: .*data-09 is not mounted" echo "$out"
check_out "n=8: it says what to do" "mount it \(hs bulk-mount\)" echo "$out"
# without a parity disk, replace refuses and remove takes online data disks only: neither is advised
check "n=8: it advises no command that would refuse" test -z "$(grep -E 'hs pool bulk (replace|remove)' <<<"$out")"
if echo ata-TEST_sps8 | HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks ata-TEST_spd8 --spare ata-TEST_sps8 >"$WORK/spare8.log" 2>&1; then fail "n=8: the run must be refused"; else pass "n=8: the run is refused"; fi
check "n=8: no sync was started" test ! -e "$FAKE_OUT/sum"
check_eq "n=8: the spare has no label" "" "$(blkid -s LABEL -o value /dev/disk/by-id/ata-TEST_sps8 2>/dev/null)"
check_eq "n=8: the spare is byte for byte unchanged" "$spare_before" "$(devsum sps8)"
check_eq "n=8: the data disk is unchanged" "$before" "$(devsum spd8)"
check_eq "n=8: nothing is recorded" "0" "$(ls "$HS_ADOPTING_DIR" 2>/dev/null | wc -l | tr -d ' ')"
rm -f "$HS_SNAPRAID_MEMBERS" "$HS_ADOPTING_DIR"/*

echo "-- n=9: an old second parity disk that is gone: the sync would refuse on it, so the spare is not erased"
wipe_spares
make_disk spd9 ext4; mkloop sps9 400M >/dev/null
export FAKE_N=9 FAKE_OUT=$WORK/fake9; mkdir -p "$FAKE_OUT"
before=$(devsum spd9); spare_before=$(devsum sps9)
echo bulk-parity-2 > "$HS_SNAPRAID_MEMBERS"
out=$(HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks ata-TEST_spd9 --spare ata-TEST_sps9 --dry-run 2>&1 || true)
check_out "n=9: the dry run refuses and names the member" "Not possible now: .*parity-2 is not mounted" echo "$out"
check_out "n=9: it says how to take a dead parity disk out" "hs bulk-mount.*gone for good.*hs pool bulk remove parity-2" echo "$out"
if echo ata-TEST_sps9 | HS_BULK_SYNC=$WORK/fake-sync.sh pool bulk --role adopt --disks ata-TEST_spd9 --spare ata-TEST_sps9 >"$WORK/spare9.log" 2>&1; then fail "n=9: the run must be refused"; else pass "n=9: the run is refused"; fi
check_eq "n=9: the spare has no label" "" "$(blkid -s LABEL -o value /dev/disk/by-id/ata-TEST_sps9 2>/dev/null)"
check_eq "n=9: the spare is byte for byte unchanged" "$spare_before" "$(devsum sps9)"
check_eq "n=9: the data disk is unchanged" "$before" "$(devsum spd9)"
check_eq "n=9: nothing is recorded" "0" "$(ls "$HS_ADOPTING_DIR" 2>/dev/null | wc -l | tr -d ' ')"
rm -f "$HS_ADOPTING_DIR"/*
# the old first parity disk is another matter: the spare takes its name and is mounted before the sync, which then has nothing to refuse
wipe_spares
echo bulk-parity-1 > "$HS_SNAPRAID_MEMBERS"
out=$(pool bulk --role adopt --disks ata-TEST_spd9 --spare ata-TEST_sps9 --dry-run 2>&1 || true)
check_out "n=9: the entry of the old first parity disk does not stand in the way" "Dry run: nothing changed" echo "$out"

echo "-- n=10: a healthy array with parity is not refused"
mkfs.ext4 -q -F -L bulk-parity-1 "$(readlink -f /dev/disk/by-id/ata-TEST_sps9)" >/dev/null 2>&1
udevadm settle 2>/dev/null || true
mkdir -p /mnt/bulk/parity-1; mount "$(readlink -f /dev/disk/by-id/ata-TEST_sps9)" /mnt/bulk/parity-1
printf '%s\n' bulk-data-01 bulk-parity-1 > "$HS_SNAPRAID_MEMBERS"
check "n=10: its data disk and its parity disk are mounted" bash -c 'mountpoint -q /mnt/bulk/data-01 && mountpoint -q /mnt/bulk/parity-1'
out=$(pool bulk --role adopt --disks ata-TEST_spd9 --dry-run 2>&1 || true)
check_out "n=10: adopting into it goes through" "Dry run: nothing changed" echo "$out"
mkloop sps10 400M >/dev/null
out=$(pool bulk --role adopt --disks ata-TEST_spd9 --spare ata-TEST_sps10 --dry-run 2>&1 || true)
check_out "n=10: --spare gets the answer it always got" "spare is for an array without a parity disk" echo "$out"
umount /mnt/bulk/parity-1
rm -f "$HS_SNAPRAID_MEMBERS"

echo "-- n=7: a daemon that the mount script leaves behind does not keep the lock"
# The real manage-pool.sh with the merge NOT skipped, from a copy of scripts/ in which bulk-mount.sh is a stand-in: it mounts the disks that
# are being adopted read-only (this test's loop devices only) and leaves a long-lived process behind, as mergerfs does.
wipe_spares
make_disk spd7 ext4; mkloop sps7 400M >/dev/null
export FAKE_N=7 FAKE_OUT=$WORK/fake7; mkdir -p "$FAKE_OUT"
mkdir -p "$WORK/tree"; cp -a "$SCRIPTS" "$WORK/tree/scripts"
check "n=7: the first adopted disk is mounted" mountpoint -q /mnt/bulk/data-01
echo bulk-data-01 > "$HS_SNAPRAID_MEMBERS"   # a member that is mounted does not stand in the way
cat > "$WORK/tree/scripts/bulk-mount.sh" <<'FAKE'
#!/usr/bin/env bash
. "$(dirname "$0")/lib/bulkpath.sh"
for r in "$HS_ADOPTING_DIR"/*; do
  [ -f "$r" ] || continue
  dev=$(blkid -U "${r##*/}") && grep -qx "$dev" "$TEST_LOOPS" || continue
  dir=$(disk_dir "$(head -n1 "$r")"); mkdir -p "$dir"
  mountpoint -q "$dir" || mount -o ro,noload "$dev" "$dir"
done
sleep 300 </dev/null >/dev/null 2>&1 &
echo $! >> "$FAKE_OUT/daemons"
FAKE
if echo ata-TEST_sps7 | env -u HS_ADOPT_SKIP_MERGE TEST_LOOPS="$LOOPS" HS_BULK_SYNC="$WORK/fake-sync.sh" bash "$WORK/tree/scripts/manage-pool.sh" bulk --role adopt --disks ata-TEST_spd7 --spare ata-TEST_sps7 >"$WORK/spare7.log" 2>&1; then pass "n=7: adopting with the merge step succeeds"; else fail "n=7: adopting with the merge step ($(tail -n 3 "$WORK/spare7.log" | tr '\n' ' '))"; fi
check_eq "n=7: the mount script ran twice (before the sync and after the move)" "2" "$(wc -l < "$FAKE_OUT/daemons" 2>/dev/null | tr -d ' ')"
call=0
while read -r d; do
  call=$((call + 1))
  check "n=7: daemon $call is still running" kill -0 "$d"
  holds=no
  for fd in "/proc/$d/fd"/*; do [ ! "$fd" -ef "$HS_LOCK" ] || holds=yes; done
  check_eq "n=7: daemon $call has no descriptor of the lock" "no" "$holds"
done < <(cat "$FAKE_OUT/daemons" 2>/dev/null)
check "n=7: the lock is free while the daemons run" flock -n "$HS_LOCK" true
while read -r d; do kill "$d" 2>/dev/null || true; done < <(cat "$FAKE_OUT/daemons" 2>/dev/null)
rm -f "$HS_SNAPRAID_MEMBERS"
wipe_spares
unset HS_ADOPTING_DIR FAKE_N FAKE_OUT

# ── Unraid disks (docs/PLAN-storage-nas.md D8, step 7): the plan only, nothing is written ──
export HS_DISK_PASSPHRASE=$UNRAID_PASS
dev_sum() { blkid -p -o export "${1}p1" 2>/dev/null | md5sum; }
echo "-- Unraid: one partition, files owned 99:100, the same top folder on two disks"
if unraid_data ux1 xfs && unraid_data ux2 xfs; then
  p=${UNRAID_DEV}p1
  sum=$(dev_sum "$UNRAID_DEV")
  out=$(pool bulk --role adopt --disks ata-TEST_ux1,ata-TEST_ux2 --merge --dry-run 2>&1 || true)
  check_out "xfs in a partition is adoptable: the plan lists its own folder" "Own-ux1" echo "$out"
  check_out "the same top folder on two disks is merged" "merged with folders of the same name\): .*Shared" echo "$out"
  check_eq "the dry run changed nothing on the disk" "$sum" "$(dev_sum "$UNRAID_DEV")"
  m=$WORK/m-own; mkdir -p "$m"; mount -o ro,norecovery "$p" "$m"
  check_eq "the files belong to 99:100" "99:100" "$(stat -c %u:%g "$m/Media/Movies/ux2.mkv" 2>/dev/null || stat -c %u:%g "$m/Media/Movies/ux1.mkv")"
  umount "$m"
  out=$(bash "$SCRIPTS/migrate-check.sh" 2>&1 || true)
  check_out "migrate check: xfs can be adopted" "ata-TEST_ux1.*xfs.*can be adopted" echo "$out"
else skip "Unraid xfs disks: $UNRAID_WHY"; fi

echo "-- Unraid: btrfs and LUKS (xfs inside) are adoptable"
if unraid_data ub1 btrfs; then
  out=$(pool bulk --role adopt --disks ata-TEST_ub1 --dry-run 2>&1 || true)
  check_out "btrfs in a partition is adoptable" "btrfs.*Own-ub1|Own-ub1" echo "$out"
else skip "Unraid btrfs disk: $UNRAID_WHY"; fi
if unraid_data ul1 xfs luks; then
  out=$(pool bulk --role adopt --disks ata-TEST_ul1 --dry-run 2>&1 || true)
  check_out "LUKS with xfs inside opens with the passphrase and is adoptable" "encrypted: unlocked" echo "$out"
  check_out "the LUKS disk shows its folders" "Own-ul1" echo "$out"
  # "not a free disk" for ul1 was seen once on CI, cause unknown: say what the listing could see (only on that failure; nothing is run again)
  case "$out" in *"'ata-TEST_ul1' is not a free disk"*)
    d=$(readlink -f /dev/disk/by-id/ata-TEST_ul1)
    fail "ul1 state: $({ echo "dev $d links: $(find /dev/disk/by-id -lname "*/${d##*/}" -printf '%f ')"; lsblk -nr -o NAME,SIZE,TYPE,FSTYPE,LABEL,MOUNTPOINT "$d"
      blkid -p "${d}p1"; ls "/sys/class/block/${d##*/}p1/holders"; } 2>&1 | tr '\n' ';')" ;;
  esac
else skip "Unraid LUKS disk: $UNRAID_WHY"; fi

echo "-- Unraid: a parity disk has no file system"
if unraid_parity up1 200M; then
  check_eq "the parity partition has no file system" "" "$(blkid -p -o value -s TYPE "${UNRAID_DEV}p1" 2>/dev/null)"
  out=$(pool bulk --role adopt --disks ata-TEST_up1 --dry-run 2>&1 || true)
  check_out "a parity disk is not adopted (no data on it)" "expected exactly one" echo "$out"
  if [ -b "/dev/disk/by-id/ata-TEST_ux1" ]; then
    out=$(bash "$SCRIPTS/migrate-check.sh" --parity ata-TEST_up1 2>&1 || true)
    check_out "a parity disk smaller than the data disks is refused" "smaller than the largest data disk" echo "$out"
  fi
else skip "Unraid parity disk: $UNRAID_WHY"; fi

echo "-- Unraid: refused, with the reason"
if unraid_zfs uz1; then
  out=$(pool bulk --role adopt --disks ata-TEST_uz1 --dry-run 2>&1 || true)
  check_out "a ZFS array disk is refused" "formatted with ZFS" echo "$out"
  check_out "migrate check names ZFS" "ata-TEST_uz1.*ZFS" bash "$SCRIPTS/migrate-check.sh"
else skip "ZFS array disk: $UNRAID_WHY"; fi
if unraid_btrfs_multi um1 um2; then
  out=$(pool bulk --role adopt --disks ata-TEST_um1 --dry-run 2>&1 || true)
  check_out "a multi-device btrfs is refused" "one of 2 devices of one btrfs" echo "$out"
  check_out "migrate check names the multi-device btrfs" "REFUSED.*multi-device btrfs" bash "$SCRIPTS/migrate-check.sh"
else skip "multi-device btrfs: $UNRAID_WHY"; fi
if unraid_keyfile_luks uk1; then
  out=$(pool bulk --role adopt --disks ata-TEST_uk1 --dry-run 2>&1 || true)
  check_out "a LUKS disk that only a key file opens is refused" "key file only" echo "$out"
else skip "key file LUKS: $UNRAID_WHY"; fi
if unraid_dirty_xfs ud1; then
  sum=$(dev_sum "$UNRAID_DEV")
  out=$(pool bulk --role adopt --disks ata-TEST_ud1 --dry-run 2>&1 || true)
  check_out "a dirty xfs log is refused in the plan" "dirty log" echo "$out"
  check_out "migrate check names the dirty log" "ata-TEST_ud1.*dirty log" bash "$SCRIPTS/migrate-check.sh"
  check_eq "the dirty disk was not written to" "$sum" "$(dev_sum "$UNRAID_DEV")"
  rm -rf "$WORK/fakebin"
else skip "dirty xfs log: $UNRAID_WHY"; fi
unset HS_DISK_PASSPHRASE

echo "-- Unraid (D10): a reserved folder name gets a suffix when merged"
if unraid_disk uw1 300M; then
  mkfs.ext4 -q -F "${UNRAID_DEV}p1" >/dev/null 2>&1
  m=$WORK/m-uw1; mkdir -p "$m"; mount "${UNRAID_DEV}p1" "$m"
  mkdir -p "$m/Global" "$m/Media"; echo g > "$m/Global/g.txt"; echo m > "$m/Media/m.txt"
  umount "$m"
  out=$(pool bulk --role adopt --disks ata-TEST_uw1 --merge --dry-run 2>&1 || true)
  check_out "merged: the reserved name is renamed in the plan" "renamed: 'Global' is a reserved share name, it becomes 'Global-adopted'" echo "$out"
  out=$(pool bulk --role adopt --disks ata-TEST_uw1 --dry-run 2>&1 || true)
  check_out "per disk: only the note, no rename" "note: 'Global' is a reserved share name" echo "$out"
else skip "reserved names: $UNRAID_WHY"; fi

echo "-- Unraid (D11): an encrypted disk opened with the Unraid passphrase gets this server's passphrase as a key slot after the header backup"
if _unraid_need cryptsetup mkfs.ext4 && dm_works && unraid_disk ue1 300M; then
  dev=$UNRAID_DEV
  _unraid_luks "${dev}p1" hs-unraid-ue1 pass && mkfs.ext4 -q -F /dev/mapper/hs-unraid-ue1 >/dev/null 2>&1
  m=$WORK/m-ue1; mkdir -p "$m"; mount /dev/mapper/hs-unraid-ue1 "$m"; mkdir -p "$m/Media"; echo e > "$m/Media/e.txt"; umount "$m"
  cryptsetup close hs-unraid-ue1
  export HS_DISK_PASSPHRASE=server-pass-1 HS_LUKS_HEADERS=$WORK/luks-headers
  printf %s "$UNRAID_PASS" > "$WORK/unraid-pass"; chmod 600 "$WORK/unraid-pass"
  mkdir -p "$HS_STATE_DIR"
  # this server already has an encrypted disk (a recorded uuid), so the Unraid passphrase is only opening
  echo "00000000-0000-0000-0000-000000000000" > "$HS_STATE_DIR/luks-uuids"
  cp "$WORK/unraid-pass" "$WORK/unraid-pass.dry"
  out=$(HS_UNRAID_PASSPHRASE_FILE=$WORK/unraid-pass.dry pool bulk --role adopt --disks ata-TEST_ue1 --merge --dry-run 2>&1 || true)
  check_out "the plan names the key slot and the header write" "key slot after the header backup" echo "$out"
  check "the dry run wrote no header backup" test ! -e "$WORK/luks-headers"
  if printf %s server-pass-1 | cryptsetup open --test-passphrase --key-file - "${dev}p1" 2>/dev/null; then fail "before: the server passphrase does not open the disk"; else pass "before: the server passphrase does not open the disk"; fi
  cryptsetup close "hs-$(cryptsetup luksUUID "${dev}p1" | tr -d - | cut -c1-12)" 2>/dev/null || true   # the dry run left it open
  HS_UNRAID_PASSPHRASE_FILE=$WORK/unraid-pass HS_DISK_PASSPHRASE=server-pass-1 pool bulk --role adopt --disks ata-TEST_ue1 --merge --yes >"$WORK/adopt-ue1.log" 2>&1 || true
  check "a header backup exists" test -s "$WORK/luks-headers/$(cryptsetup luksUUID "${dev}p1").img"
  if printf %s server-pass-1 | cryptsetup open --test-passphrase --key-file - "${dev}p1" 2>/dev/null; then pass "after: this server's passphrase opens the disk"; else fail "after: this server's passphrase opens the disk ($(tail -3 "$WORK/adopt-ue1.log" | tr '\n' ' '))"; fi
  if printf %s "$UNRAID_PASS" | cryptsetup open --test-passphrase --key-file - "${dev}p1" 2>/dev/null; then pass "the Unraid passphrase still opens it"; else fail "the Unraid passphrase still opens it"; fi
  check "the unraid passphrase file was consumed" test ! -e "$WORK/unraid-pass"
  rm -f "$HS_STATE_DIR/luks-uuids"; unset HS_LUKS_HEADERS
  export HS_DISK_PASSPHRASE=$UNRAID_PASS
else skip "LUKS key slot: ${UNRAID_WHY:-device-mapper is not usable here}"; fi

echo "-- long folder names (issue 1245): the share is cut to 41 characters, the plan says so, two folders never become one share"
wipefs -a -q /dev/disk/by-id/ata-TEST_sps1 /dev/disk/by-id/ata-TEST_sps2 /dev/disk/by-id/ata-TEST_sps3 2>/dev/null || true
LONGDIR=CommunityApplicationsAppdataBackup
dev=$(mkloop long1 300M); mkfs.ext4 -q -F "$dev" >/dev/null 2>&1
m=$WORK/m-long1; mkdir -p "$m"; mount "$dev" "$m"; mkdir -p "$m/$LONGDIR"; echo l > "$m/$LONGDIR/f"; umount "$m"
sum=$(md5sum < "$dev")
out=$(pool bulk --role adopt --disks ata-TEST_long1 --dry-run 2>&1 || true)
check_out "the plan says the name is shortened" "shortened: '$LONGDIR' is too long for a share name" echo "$out"
planned=$(sed -n "s/^ *$LONGDIR -> //p" <<<"$out" | head -n 1)
check_eq "the planned share name has 41 characters" 41 "${#planned}"
check_eq "the dry run wrote nothing" "$sum" "$(md5sum < "$dev")"
echo bulk | pool bulk --role adopt --disks ata-TEST_long1 >"$WORK/adopt-long1.log" 2>&1
where=$(findmnt -rn -o TARGET --source "$(readlink -f /dev/disk/by-id/ata-TEST_long1)" | head -n 1)
check_eq "the folder got the planned name" l "$(cat "$where/shares/$planned/f" 2>/dev/null)"
dev=$(mkloop twins 300M); mkfs.ext4 -q -F "$dev" >/dev/null 2>&1
m=$WORK/m-twins; mkdir -p "$m"; mount "$dev" "$m"; mkdir -p "$m/My Media" "$m/my-media"; umount "$m"
sum=$(md5sum < "$dev")
if out=$(echo bulk | pool bulk --role adopt --disks ata-TEST_twins 2>&1); then fail "two folders with one share name must be refused"; else pass "two folders with one share name are refused"; fi
check_out "the refusal says why" "Two folders never become one share" echo "$out"
check_eq "nothing was written to the refused disk" "$sum" "$(md5sum < "$dev")"

echo "-- the disk with a dirty or foreign filesystem is refused, not changed"
dev=$(mkloop ntfsish 100M)
printf 'NTFS    ' | dd of="$dev" bs=1 seek=3 conv=notrunc 2>/dev/null
out=$(pool bulk --role adopt --disks ata-TEST_ntfsish --dry-run 2>&1 || true)
if grep -qiE "expected exactly one|temp-disk|not a free" <<<"$out"; then pass "an unsupported disk is refused"; else fail "an unsupported disk is refused ($out)"; fi

rm -f /etc/hs/bulk-type
finish

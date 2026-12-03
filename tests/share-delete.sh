#!/usr/bin/env bash
# scripts/share-delete.sh (the work behind `hs sys shares start <share> delete`) and the delete plan of share-change.sh.
# Fake net, manage-shares and incus: no root, no Samba, no Incus. Needs jq.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en HS_DELETE_STAMP=20261008
unset HS_CALLER HS_GUIDED_TTY
if ! command -v jq >/dev/null 2>&1; then skip "jq is not installed: share-delete tests not run"; finish; exit $?; fi
if ! have flock || [ ! -r /proc/self/fdinfo/0 ]; then skip "no flock or no /proc/self/fdinfo (Linux only): share-delete tests not run"; finish; exit $?; fi
unset HS_ILOCK_HELD HS_BULK_HELD HS_ILOCK_VIA
LOG=$WORK/calls
VIA=$WORK/via
export HS_LOCK=$WORK/lock HS_ILOCK_DIR=$WORK/ilock HS_MACHINE_FILE=$WORK/no-machine.toml VIA

cat > "$WORK/net" <<'FAKE'
#!/usr/bin/env bash
echo "net $*" >> "$LOG"
case "$*" in
  "conf getparm docs path") echo /bulk/shares/docs ;;
  "conf getparm cached path") echo /bulk/shares/cached ;;
  "conf getparm fastdocs path") echo /fast/shares/fastdocs ;;
  "conf getparm other path") echo /srv/other ;;
  *"delshare"*) ;;
  *) exit 1 ;;
esac
FAKE
cat > "$WORK/manage" <<'FAKE'
#!/usr/bin/env bash
echo "manage $*" >> "$LOG"
if [ "$1" = cached ]; then echo "Not possible: the upload cache of 'cached' is on; switch it off first." >&2; exit 1; fi
[ "${FAIL_RENAME:-}" = 1 ] && [[ "$*" != *--dry-run* ]] && exit 1
echo "Rename '$1' to '$3':"
exit 0
FAKE
cat > "$WORK/incus" <<'FAKE'
#!/usr/bin/env bash
if [ "$1" = list ]; then
  # LATE=1: from the second reading on, one more instance mounts a folder of the share (a mount that appears under the lock)
  n=$(cat "$WORK/listcount" 2>/dev/null || echo 0); echo $((n + 1)) > "$WORK/listcount"
  if [ "${LATE:-}" = 1 ] && [ "$n" -ge 1 ]; then
    jq '. + [{"name":"late","devices":{"d":{"type":"disk","source":"/bulk/shares/docs/x","path":"/x"}}}]' "$WORK/list.json"
  else
    cat "$WORK/list.json"
  fi
elif [ "$1" = query ]; then
  case "$2" in
    */sonarr) [ "${LOCK_SONARR:-}" = 1 ] && echo '{"config":{"user.hs.managed_by":"docker"}}' || echo '{}' ;;
    *) echo '{}' ;;
  esac
else
  echo "incus $*" >> "$LOG"
  # how the change came (HS_ILOCK_VIA) and whether the instance was locked at that moment
  if [ -e "$HS_ILOCK_DIR/instance/$4" ] && ! flock -n -x "$HS_ILOCK_DIR/instance/$4" true; then s=locked; else s=free; fi
  echo "$4 via=${HS_ILOCK_VIA:-0} $s" >> "$VIA"
fi
FAKE
cat > "$WORK/list.json" <<'JSON'
[
 {"name":"jellyfin","devices":{"media":{"type":"disk","source":"/bulk/shares/docs","path":"/media"}}},
 {"name":"sonarr","devices":{"tv":{"type":"disk","source":"/bulk/shares/docs/tv","path":"/data"},"other":{"type":"disk","source":"/bulk/shares/docs-more","path":"/x"}}},
 {"name":"fastmount","devices":{"f":{"type":"disk","source":"/fast/shares/fastdocs","path":"/f"}}},
 {"name":"immich","devices":{"photos":{"type":"disk","source":"/bulk/sensitive/immich","path":"/mnt/immich"}}}
]
JSON
chmod +x "$WORK/net" "$WORK/manage" "$WORK/incus"
export WORK LOG HS_NET=$WORK/net HS_MANAGE_SHARES=$WORK/manage HS_INCUS=$WORK/incus
D="bash $SCRIPTS/share-delete.sh"

echo "-- the dry run lists the steps and changes nothing"
: > "$LOG"
check_eq "dry run" "  incus config device remove jellyfin media
  incus config device remove sonarr tv
  hs share docs rename docs.deleted-20261008
  net conf delshare docs.deleted-20261008" "$($D docs --dry-run)"
! grep -q '^incus' "$LOG" && pass "no device was touched" || fail "the dry run touched an instance"
check "the dry run takes no lock (no storage lock file, no instance lock folder)" test ! -e "$HS_LOCK" -a ! -e "$HS_ILOCK_DIR"

echo "-- a refusal changes nothing"
: > "$LOG"
rc=0; out=$($D cached 2>&1) || rc=$?
check_eq "refused while the upload cache is on" 1 "$rc"
echo "$out" | grep -q "upload cache" && pass "with the script's reason" || fail "reason: $out"
! grep -q '^incus\|delshare' "$LOG" && pass "nothing was detached or removed" || fail "a refusal changed something: $(cat "$LOG")"
rc=0; $D other >/dev/null 2>&1 || rc=$?
check_eq "a folder outside /bulk/shares and /bulk/sensitive" 1 "$rc"

echo "-- an instance owned by a capability refuses"
: > "$LOG"
rc=0; out=$(LOCK_SONARR=1 $D docs --dry-run 2>&1) || rc=$?
check_eq "locked mount: refused" 1 "$rc"
echo "$out" | grep -q "Docker owns 'sonarr'" && pass "names the owner" || fail "reason: $out"
! grep -q '^incus' "$LOG" && pass "nothing was touched" || fail "a locked refusal changed something"

echo "-- the real run, in order"
: > "$LOG"
check_eq "exit 0" 0 "$($D docs >/dev/null 2>&1; echo $?)"
check_eq "detach, then rename, then remove the Samba share" "incus config device remove jellyfin media
incus config device remove sonarr tv
manage docs --rename docs.deleted-20261008
net conf delshare docs.deleted-20261008" "$(grep -v 'dry-run\|getparm' "$LOG")"

echo "-- the real run holds the instances: every change came through ict, under the lock, and nothing stays locked"
check_eq "both detaches came through the check, with the instance locked" "jellyfin via=1 locked
sonarr via=1 locked" "$(cat "$VIA")"
check "the storage lock is free afterwards" flock -n "$HS_LOCK" true
check "the instance locks are free afterwards" flock -n -x "$HS_ILOCK_DIR/instance/jellyfin" -c "flock -n -x $HS_ILOCK_DIR/instance/sonarr true"

# hold <instance>: another command changes it until release
hold() {
  : > "$WORK/keep"; rm -f "$WORK/ready"
  timeout 60 bash "$SCRIPTS/lib/ilock.sh" run "$1" -- bash -c ': >"$WORK/ready"; for _ in {1..500}; do [ -e "$WORK/keep" ] || break; sleep 0.1; done' >/dev/null 2>&1 &
  for _ in {1..100}; do [ -e "$WORK/ready" ] && return 0; sleep 0.1; done
  fail "the holder did not start"
}
release() { rm -f "$WORK/keep"; wait; }

echo "-- one mounting instance is busy: refused before the first detach, nothing changed"
: > "$LOG"; : > "$VIA"
hold sonarr
rc=0; out=$($D docs 2>&1) || rc=$?
check_eq "exit 1" 1 "$rc"
check_match "the refusal names the instance" "'sonarr' is being changed" "$out"
check_eq "no device was removed, no rename, no Samba change" "" "$(grep -v 'dry-run\|getparm' "$LOG")"
check "the free one (jellyfin) was not kept either" flock -n -x "$HS_ILOCK_DIR/instance/jellyfin" true
check "and the storage lock is free" flock -n "$HS_LOCK" true
release
rm -f "$WORK/listcount"

echo "-- a mount that appears under the lock is a late take: refused when busy, nothing changed yet"
: > "$LOG"; : > "$VIA"
hold late
rc=0; out=$(LATE=1 $D docs 2>&1) || rc=$?
check_eq "exit 1" 1 "$rc"
check_match "the refusal names the new instance" "'late' is being changed" "$out"
check_eq "nothing was removed" "" "$(grep -v 'dry-run\|getparm' "$LOG")"
release
rm -f "$WORK/listcount"
: > "$LOG"; : > "$VIA"
check_eq "the same mount, free: it is detached too" 0 "$(LATE=1 $D docs >/dev/null 2>&1; echo $?)"
check_eq "three detaches, all under their locks" "jellyfin via=1 locked
late via=1 locked
sonarr via=1 locked" "$(sort "$VIA")"
rm -f "$WORK/listcount"

echo "-- the storage lock is busy: nothing is detached until it is free"
: > "$LOG"; : > "$VIA"
flock -x "$HS_LOCK" sleep 4 &
sleep 1
start=$SECONDS
$D docs >/dev/null 2>&1 &
pid=$!
sleep 1.5
check_eq "after 2 seconds nothing was removed or renamed" "" "$(grep -v 'dry-run\|getparm' "$LOG")"
wait "$pid" && pass "it ran when the lock was free" || fail "the delete failed after the wait"
check_eq "afterwards both detached" 2 "$(grep -c '^incus config device remove' "$LOG")"
check "it did wait for the lock" test $((SECONDS - start)) -ge 3
check "and the lock is free again" flock -n "$HS_LOCK" true
rm -f "$WORK/listcount"

echo "-- the storage lock follows the pool's role, not the folder: an apps pool takes none, a data pool called fast takes it"
: > "$LOG"; : > "$VIA"; rm -f "$WORK/listcount"
flock -x "$HS_LOCK" sleep 4 &
sleep 1
start=$SECONDS
check_eq "apps pool (the default fast): exit 0" 0 "$($D fastdocs >/dev/null 2>&1; echo $?)"
check "apps pool: it did not wait for the storage lock" test $((SECONDS - start)) -le 2
check_eq "apps pool: detached under the instance lock" "fastmount via=1 locked" "$(cat "$VIA")"
wait
printf '[pools.fast]\nrole = "data"\nkind = "zfs"\n' > "$WORK/data-fast.toml"
: > "$LOG"; : > "$VIA"; rm -f "$WORK/listcount"
flock -x "$HS_LOCK" sleep 4 &
sleep 1
HS_MACHINE_FILE=$WORK/data-fast.toml $D fastdocs >/dev/null 2>&1 &
pid=$!
sleep 1.5
check_eq "data pool called fast: after 2 seconds nothing was removed" "" "$(grep -v 'dry-run\|getparm' "$LOG")"
wait "$pid" && pass "data pool called fast: it ran when the lock was free" || fail "the delete failed after the wait"
check_eq "data pool called fast: detached afterwards" "fastmount via=1 locked" "$(cat "$VIA")"
rm -f "$WORK/listcount"

echo "-- the rename fails after the mounts went"
: > "$LOG"
rc=0; out=$(FAIL_RENAME=1 $D docs 2>&1) || rc=$?
check_eq "exit 1" 1 "$rc"
echo "$out" | grep -q "still published under its old name" && echo "$out" | grep -q "jellyfin:media" && pass "it says what was detached" || fail "message: $out"
! grep -q delshare "$LOG" && pass "and the Samba share is left alone" || fail "delshare ran after a failed rename"

echo "-- the plan in share-change.sh"
export HS_SHARE_DELETE=$WORK/delete HS_SHARE_OVERVIEW=$WORK/overview
cp "$SCRIPTS/share-delete.sh" "$WORK/delete"; sed -i "s|^here=.*|here=$SCRIPTS|" "$WORK/delete"
cat > "$WORK/overview" <<'FAKE'
#!/usr/bin/env bash
[ "$1" = mounts ] && printf 'jellyfin\tmedia\t/media\tro\t/x\nsonarr\ttv\t/data\trw\t/y\n'
exit 0
FAKE
chmod +x "$WORK/overview"
out=$(bash "$SCRIPTS/share-change.sh" plan docs delete 2>&1) || true
echo "$out" | grep -q '^status	ok$' && pass "plan: ok" || fail "plan: $out"
echo "$out" | grep -q '^step	detach media from the instance jellyfin$' && echo "$out" | grep -q '^step	rename the folder' && echo "$out" | grep -q '^step	remove the Samba share$' && pass "plan: the three kinds of step" || fail "steps: $out"
echo "$out" | grep -q "^danger	'docs' disappears from Samba and from the instances that mount it (jellyfin, sonarr)" && echo "$out" | grep -q '^confirm_name	docs$' && pass "plan: red, the name to type, who loses it" || fail "danger: $out"
echo "$out" | grep -q "^note	The folder stays" && pass "plan: says where the files stay" || fail "note: $out"
out=$(bash "$SCRIPTS/share-change.sh" plan cached delete 2>&1) || rc=$?
echo "$out" | grep -q '^status	refused$' && echo "$out" | grep -q 'upload cache' && pass "plan: the refusal of the rename comes through" || fail "refusal: $out"
echo "-- a start from the web: refused before the job when a mount is held, the plan still works (ADR 0038 N3)"
mkdir -p "$WORK/jobbin"
printf '#!/usr/bin/env bash\nprintf "%%s\\n" "$*" >> "%s/jobcalls"\n' "$WORK" > "$WORK/jobbin/systemd-run"; chmod +x "$WORK/jobbin/systemd-run"
rm -f "$WORK/jobcalls"
hold sonarr
rc=0; out=$(PATH=$WORK/jobbin:$PATH bash "$SCRIPTS/share-change.sh" start docs delete --confirm docs 2>&1 </dev/null) || rc=$?
check_eq "start: refused" 1 "$rc"
check_match "start: it names the busy instance" "'sonarr' is being changed" "$out"
check "start: no job was started" test ! -s "$WORK/jobcalls"
check "start: nothing is kept (the free instance is not locked)" flock -n -x "$HS_ILOCK_DIR/instance/jellyfin" true
out=$(bash "$SCRIPTS/share-change.sh" plan docs delete 2>&1) || true
echo "$out" | grep -q '^status	ok$' && pass "the plan of the held mount still works" || fail "plan: $out"
release
rc=0; out=$(PATH=$WORK/jobbin:$PATH bash "$SCRIPTS/share-change.sh" start docs delete --confirm docs 2>&1 </dev/null) || rc=$?
check_eq "start with the instances free: exit 0" 0 "$rc"
check "start with the instances free: the job was started" test -s "$WORK/jobcalls"
check "start: and it holds nothing afterwards" flock -n -x "$HS_ILOCK_DIR/instance/sonarr" true

echo "-- the folder was deleted by hand: only the dead share goes"
mkdir -p "$WORK/bulk/shares" "$WORK/bulk/sensitive"
export HS_BULK=$WORK/bulk HS_LOCK=$WORK/lock HS_LOCKED_FLAG=$WORK/no-such-flag
sed -i 's|/bulk/shares/docs$|'"$WORK"'/bulk/shares/docs|' "$WORK/net" 2>/dev/null || true
cat > "$WORK/net" <<'FAKE'
#!/usr/bin/env bash
echo "net $*" >> "$LOG"
case "$*" in
  "conf getparm gone path") echo "$HS_BULK/shares/gone" ;;
  *"delshare"*) ;;
  *) exit 1 ;;
esac
FAKE
: > "$LOG"
case "$($D gone --dry-run)" in *"net conf delshare gone"*) pass "dry run: just the Samba share" ;; *) fail "gone dry run" ;; esac
! grep -q rename <<<"$($D gone --dry-run)" && pass "no rename step" || fail "rename step for a gone folder"
check_eq "exit 0" 0 "$($D gone >/dev/null 2>&1; echo $?)"
check_eq "only delshare ran" "net conf delshare gone" "$(grep -v 'getparm' "$LOG")"
mkdir "$WORK/bulk/shares/gone"
: > "$LOG"
$D gone >/dev/null 2>&1 || true
grep -q "^manage gone --rename" "$LOG" && pass "folder present: the normal rename path" || fail "folder present, no rename"
unset HS_BULK
finish

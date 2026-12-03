#!/usr/bin/env bash
# hs share <share> rename and hs share <share> cache on|off, and the instance lock (#1339, ADR 0038 JR10, JR42): every instance that
# mounts the share is locked after the storage lock and before the first change, so one that is busy refuses the command while nothing has
# moved; the list is read again under the lock and a name that appeared is a late take; the changes go through ict. What the cache
# commands start for long (the mount script, the mover) gets no lock descriptor. The web's start of both is refused before the job.
# Real flock (Linux only). Stand-ins for incus, net, zfs and the mount scripts: no root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! real_flock; then skip "no flock or no /proc/self/fdinfo (Linux only): share-rename-cache-lock not run"; finish; exit $?; fi
have jq || { skip "the instance lock tests of rename and cache need jq"; finish; exit $?; }

export HS_LANG=en HS_PLAIN=1 HS_STATE_DIR=$WORK/state HS_BULK=$WORK/bulk HS_BULK_TYPE_FILE=$WORK/bulk-type HS_MNT_BULK=$WORK/mnt
export HS_MACHINE_FILE=$WORK/no-machine.toml HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_LIVE_LOG=$WORK/live.log HS_AUDIT_OFF=1
export HS_CACHE_ROOT=$WORK/cache HS_LOCKED_FLAG=$WORK/no-flag HS_SETTINGS_DIR=$WORK/settings
unset HS_CALLER HS_GUIDED_TTY HS_ILOCK_HELD HS_BULK_HELD HS_JOB_ID HS_JOB_UNIT HS_JOB_PID HS_OWNER
BIN=$WORK/bin; S=$SCRIPTS
export LOG=$WORK/calls.log LOCKS=$WORK/locks.log WORK
mkdir -p "$BIN" "$HS_STATE_DIR" "$HS_BULK/shares/docs" "$HS_BULK/sensitive" "$HS_SETTINGS_DIR"

cat > "$BIN/state-of" <<'FAKE'
#!/usr/bin/env bash
if [ -e "$HS_ILOCK_DIR/instance/$1" ] && ! flock -n -x "$HS_ILOCK_DIR/instance/$1" true; then echo locked; else echo free; fi
FAKE
# web mounts the share, db does not; with $WORK/late the second look at the instances also finds zed (it started to mount the share
# after the first look). Every change is written down: is the instance locked now, and did it come through ict (HS_ILOCK_VIA).
cat > "$BIN/incus" <<'FAKE'
#!/usr/bin/env bash
echo "incus $*" >> "$LOG"
changed() { echo "$1 $(state-of "$1") via=${HS_ILOCK_VIA:-0} :: $2" >> "$LOCKS"; }
looked() { n=$(cat "$WORK/looks.$1" 2>/dev/null || echo 0); echo $((n + 1)) > "$WORK/looks.$1"; }
share=$HS_BULK/shares/docs
case "$*" in
  "list -c n -f csv")
    looked csv
    printf 'db\nweb\n'; [ "$n" -lt 1 ] || [ ! -e "$WORK/late" ] || printf 'zed\n' ;;
  "query /1.0/instances/web"|"query /1.0/instances/zed")
    printf '{"devices":{"docs":{"type":"disk","source":"%s","path":"/docs"}}}\n' "$share" ;;
  "query /1.0/instances/"*) echo '{"devices":{}}' ;;
  "list -f json")
    looked json
    users='{"name":"web","status":"Running","expanded_devices":{"docs":{"type":"disk","source":"'$share'"}}}'
    [ "$n" -lt 1 ] || [ ! -e "$WORK/late" ] || users+=',{"name":"zed","status":"Running","expanded_devices":{"docs":{"type":"disk","source":"'$share'"}}}'
    echo "[$users]" ;;
  "config device set "*) changed "$4" "$*" ;;
  "restart "*) changed "$2" "$*" ;;
esac
exit 0
FAKE
cat > "$BIN/net" <<'FAKE'
#!/usr/bin/env bash
echo "net $*" >> "$LOG"
case "$*" in
  "conf listshares") printf 'docs\nmedia\n' ;;
  "conf getparm docs path") echo "$HS_BULK/shares/docs" ;;
  "conf showshare docs") printf '[docs]\n\tpath = %s/shares/docs\n' "$HS_BULK" ;;
  "conf showshare"*|"conf getparm"*) exit 1 ;;
esac
exit 0
FAKE
cat > "$BIN/zfs" <<'FAKE'
#!/usr/bin/env bash
echo "zfs $*" >> "$LOG"
case "$*" in
  "list -H -o name "*/shares/docs|"list -H fast/hs-cache") ;;
  "rename"*|"create"*|"mount"*) ;;
  *) exit 1 ;;
esac
FAKE
for c in smbcontrol sharesec; do printf '#!/usr/bin/env bash\necho "%s $*" >> "$LOG"\n' "$c" > "$BIN/$c"; done
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/mountpoint"
printf '#!/usr/bin/env bash\necho "systemd-run $*" >> "$LOG"\n' > "$BIN/systemd-run"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/systemctl"
# the mount script and the mover: do they hold a lock, and what they leave running
for c in bulkmount cachemover; do
  cat > "$WORK/$c" <<'FAKE'
#!/usr/bin/env bash
holds=no
for fd in /proc/$$/fd/*; do
  for f in "$HS_LOCK" "$HS_ILOCK_DIR/instance-all" "$HS_ILOCK_DIR"/instance/*; do [ ! "$fd" -ef "$f" ] || holds=yes; done
done
echo "${0##*/} holds=$holds env=${HS_ILOCK_HELD:-}${HS_BULK_HELD:-}${HS_BULK_LOCKED:-}" >> "$WORK/standins"
sleep 120 </dev/null >/dev/null 2>&1 &
echo $! >> "$WORK/daemons"
FAKE
done
printf '#!/usr/bin/env bash\necho "plan"\n' > "$WORK/manage-shares"
printf '#!/usr/bin/env bash\ncase "$1" in mounts) printf "web\\tdocs\\t/docs\\trw\\t%%s\\n" "$HS_BULK/shares/docs" ;; esac\n' > "$WORK/overview"
/usr/bin/chmod +x "$BIN"/* "$WORK/bulkmount" "$WORK/cachemover" "$WORK/manage-shares" "$WORK/overview"
export PATH="$BIN:$PATH" HS_INCUS=$BIN/incus HS_SYSTEMCTL=$BIN/systemctl HS_BULK_MOUNT=$WORK/bulkmount HS_CACHE_MOVER=$WORK/cachemover
kill_daemons() { local d; while read -r d; do kill "$d" 2>/dev/null || true; done < <(cat "$WORK/daemons" 2>/dev/null); rm -f "$WORK/daemons"; }
trap 'kill_daemons; cleanup' EXIT

fresh() {
  kill_daemons; : > "$LOG"; : > "$LOCKS"; rm -f "$WORK/late" "$WORK"/looks.* "$WORK/standins" "$HS_LOCK_ADMIN"; rc=0
  rm -rf "$HS_CACHE_ROOT"; mkdir -p "$HS_CACHE_ROOT/shares/docs"
  rm -rf "$HS_BULK/shares/newdocs"; mkdir -p "$HS_BULK/shares/docs"
  echo zfs > "$HS_BULK_TYPE_FILE"
}
run_() { rc=0; out=$(timeout 60 "$@" </dev/null 2>&1) || rc=$?; }
rename() { run_ bash "$S/manage-shares.sh" docs --rename newdocs; }
cache() { echo snapraid > "$HS_BULK_TYPE_FILE"; run_ bash "$S/share-cache.sh" docs "$@"; }
no_changes() { [ ! -s "$LOCKS" ] && ! grep -qE '^(zfs (rename|create|mount)|smbcontrol|sharesec|net conf (addshare|delshare|setparm))' "$LOG"; }
all_under_lock() { [ -s "$LOCKS" ] && ! grep -qv ' locked via=1 :: ' "$LOCKS"; }
changed_under_lock() { grep -q "^$1 locked via=1 :: $2\$" "$LOCKS"; }
# check_busy_terminal "what": a person at the terminal (no HS_CALLER) reads one failure line that names the holder, no machine lines
check_busy_terminal() {
  if [ "$rc" = 1 ] && grep -Eq "^  ✗ $HOLDER_BUSY\$" <<<"$out" && ! grep -qE '^(status|reason|code)	' <<<"$out"
  then pass "$1"; else fail "$1 (rc $rc: $(head -c 300 <<<"$out" | tr '
' ' '))"; fi
}
leftovers_free() {   # the lock is free, and nothing that still runs has a lock
  local d fd f holds=no
  while read -r d; do
    for fd in "/proc/$d/fd"/*; do
      for f in "$HS_LOCK" "$HS_ILOCK_DIR/instance-all" "$HS_ILOCK_DIR"/instance/*; do [ ! "$fd" -ef "$f" ] || holds=yes; done
    done
  done < <(cat "$WORK/daemons" 2>/dev/null)
  [ "$holds" = no ] && instances_free && flock -n "$HS_LOCK" true
}

echo "-- rename: a user that is free is changed under its lock, through ict"
fresh
rename
check_eq "exit 0" 0 "$rc"
check_match "it says so" "Done: 'docs' is now 'newdocs'" "$out"
check_eq "the device and the restart" 2 "$(grep -c . "$LOCKS")"
check "both under the lock of web and through ict" all_under_lock
check "the device now points at the new folder" changed_under_lock web "config device set web docs source=$HS_BULK/shares/newdocs"
check "the instance that does not mount it is not touched" test -z "$(grep '^db ' "$LOCKS")"
check "the locks are free afterwards" instances_free
check "and the storage lock" flock -n "$HS_LOCK" true

echo "-- rename: a busy user refuses it before anything moves (JR12)"
fresh; hold_instance web
rename
check_busy_terminal "at the terminal: one failure line, with the holder named"
check "nothing is changed: no folder, Samba, device or restart" no_changes
check "the share is still called docs" test -d "$HS_BULK/shares/docs"
fresh
HS_CALLER=job rename
check_busy "a job gets the refusal lines and the code"
release_instance
rename
check_eq "free again: it runs" 0 "$rc"
check "and changes under the lock" all_under_lock

echo "-- rename: a user that appeared after the first look is a late take"
fresh; : > "$WORK/late"
rename
check_eq "free: exit 0" 0 "$rc"
check_eq "read twice" 2 "$(cat "$WORK/looks.csv")"
check_eq "both users: device and restart each" 4 "$(grep -c . "$LOCKS")"
check "all under their locks and through ict" all_under_lock
check "zed too" changed_under_lock zed "restart zed"
fresh; : > "$WORK/late"; hold_instance zed
HS_CALLER=job rename
check_eq "zed busy: exit 1" 1 "$rc"
check_match "it is the plain busy refusal, not the order refusal" '^code	instance\.busy$' "$out"
check_match "naming zed's holder" "^reason	'zed' is being changed by" "$out"
check "nothing is changed" no_changes
check "web, which was free, is not kept locked" flock -n -x "$HS_ILOCK_DIR/instance/web" true
release_instance

echo "-- rename: a caller that holds the instance"
fresh
run_ bash -c '. "$1/lib/ilock.sh"; bulk_lock_wait 5 || exit 9; ilock_hold web; bash "$1/manage-shares.sh" docs --rename newdocs' holder.sh "$S"
check_eq "inherited: exit 0" 0 "$rc"
check "changes under its lock" all_under_lock

echo "-- rename: no user takes no instance lock"
fresh; rm -rf "$HS_ILOCK_DIR"
mkdir -p "$WORK/empty-incus"
printf '#!/usr/bin/env bash\necho "incus $*" >> "$LOG"\nexit 0\n' > "$WORK/empty-incus/incus"; /usr/bin/chmod +x "$WORK/empty-incus/incus"
run_ env PATH="$WORK/empty-incus:$PATH" bash "$S/manage-shares.sh" docs --rename newdocs
check_eq "exit 0" 0 "$rc"
check "no lock folder is made" test ! -e "$HS_ILOCK_DIR/instance"

echo "-- cache off: the same, and nothing long-lived keeps a lock"
fresh; hold_instance web
cache off --restart
check_busy_terminal "busy, at the terminal: one failure line, with the holder named"
check "no change: no restart" test ! -s "$LOCKS"
check "the cache is not switched" test ! -e "$HS_CACHE_ROOT/shares/docs.off"
check "and nothing was started" test ! -e "$WORK/standins"
fresh
HS_CALLER=job cache off --restart
check_busy "busy, a job: the refusal lines and the code"
release_instance
fresh; hold_instance web
cache off
check_eq "without --restart a busy user is no obstacle: exit 0" 0 "$rc"
check "the mover ran" test -e "$WORK/standins"
release_instance
fresh; hold_instance web
cache off --restart --dry-run
check_eq "a dry run changes and takes nothing: exit 0" 0 "$rc"
check "and starts nothing" test ! -e "$WORK/standins"
release_instance
fresh
cache off --restart
check_eq "free: exit 0" 0 "$rc"
check_eq "the restart" 1 "$(grep -c . "$LOCKS")"
check "it ran under the lock and through ict" changed_under_lock web "restart web"
check_eq "the mount script and the mover ran, with no lock descriptor and no lock in their environment" "bulkmount holds=no env=
cachemover holds=no env=" "$(cat "$WORK/standins")"
check "what they left running holds no lock, and the locks are free" leftovers_free
fresh; : > "$WORK/late"; hold_instance zed
HS_CALLER=job cache off --restart
check_eq "a late user that is busy: exit 1" 1 "$rc"
check_match "the plain busy refusal, not the order refusal" '^code	instance\.busy$' "$out"
check_match "naming zed's holder" "^reason	'zed' is being changed by" "$out"
check "nothing was changed: no switch, no start" test ! -e "$HS_CACHE_ROOT/shares/docs.off" -a ! -e "$WORK/standins"
release_instance

echo "-- cache on"
fresh; rmdir "$HS_CACHE_ROOT/shares/docs"; hold_instance web
cache on --restart
check_busy_terminal "busy, at the terminal: one failure line, with the holder named"
check "nothing is made or started" test ! -e "$HS_CACHE_ROOT/shares/docs" -a ! -e "$WORK/standins" -a ! -s "$LOCKS"
release_instance
fresh; rmdir "$HS_CACHE_ROOT/shares/docs"
cache on --restart
check_eq "free: exit 0" 0 "$rc"
check "the restart is under the lock and through ict" changed_under_lock web "restart web"
check_eq "the mount script has no lock descriptor" "bulkmount holds=no env=" "$(cat "$WORK/standins")"
check "what it left running holds no lock, and the locks are free" leftovers_free

echo "-- web: start of rename and cache (hs sys shares start, ADR 0038 N3)"
export HS_MANAGE_SHARES=$WORK/manage-shares HS_SHARE_OVERVIEW=$WORK/overview
change() { run_ bash "$S/share-change.sh" "$@"; }
no_job() { ! grep -q '^systemd-run ' "$LOG"; }
for action in "rename --to newdocs" "cache --to off"; do
  read -r -a words <<<"$action"
  fresh; hold_instance web
  change start docs "${words[@]}"
  check_busy "start ${words[0]}: refused"
  check "start ${words[0]}: no job is started" no_job
  release_instance
  fresh
  change start docs "${words[@]}"
  check_match "start ${words[0]}: free, the job starts" '^status	started' "$out"
  check "start ${words[0]}: the request keeps no lock" instances_free
  fresh; hold_instance web
  change plan docs "${words[@]}"
  check_eq "plan ${words[0]}: a busy instance does not stop the plan" 0 "$rc"
  release_instance
done

finish

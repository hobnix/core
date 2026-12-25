#!/usr/bin/env bash
# Golden (characterization) test of the READ group of scripts/backup.sh: --state, --overview, --shares, --snapshots, --find, status, list
# and `now --dry-run`. It records today's output, bugs included; the real-server comparison is a hardware step (#1443).
# Each case runs backup.sh against a throwaway state folder and compares stdout (tests/fixtures/backup-read/<case>.out), stderr
# (<case>.err) and the exit code (<case>.rc) byte for byte with the recorded files, so a port of the group can be compared with it.
# `bash tests/backup-read-golden.sh --update` rewrites the fixtures (read the diff before you keep it).
# Pinned: HS_PLAIN=1 HS_LANG=en TZ=UTC LC_ALL=C; `date +%s` is a stand-in that says 1700000000 (a plain `date -d` is the real one), df,
# systemctl, hobnix (no volumes), HS_DC=dc1 and the restic stand-in print fixed text. Normalized by sed (normalize below): the temporary folder $WORK -> <WORK>.
# The cases of "state, overview and shares", "snapshots", "find", "config" and the status cases that reach the repository (snapshot count, size) run twice against the same fixture: once with HOBNIX_BIN pointing nowhere (the Bash way back of
# backup.sh), once with the real hobnix binary when HOBNIX_REAL_BIN names one (the `rust` job of CI does; pass line ends in " (rust)"; without it
# only the Bash pass runs: the test shards have no built binary and a skip fails there). The other cases keep the fake $BIN/hobnix (status uses `backup-volumes list`; its Rust pass uses a wrapper that hands only `backup-read` to the real binary). --update records the Bash pass only.
# No root, no disk, no real restic or Incus; needs jq.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
update=false
[ "${1:-}" != --update ] || update=true
export HS_PLAIN=1 HS_LANG=en TZ=UTC LC_ALL=C HS_STATE_DIR=$WORK/state HS_BULK=$WORK/bulk HS_BACKUP_NO_MOUNT=1 HS_BACKUP_NEW_SHARES=on
export HS_BACKUP_MOUNT=$WORK/mnt HS_BACKUP_REPO=$WORK/repo HS_VAULT_DIR=$WORK/vault HS_AUDIT_OFF=1 HS_LIVE_LOG=$WORK/live.log
# the host files of this machine (ssh keys, samba, ...) differ from runner to runner: only the state folder is the host here
export HS_BACKUP_HOST_FILES=$WORK/state
unset HS_CALLER HS_BACKUP_OFFSITE_MOUNT
FIX=$ROOT/tests/fixtures/backup-read

if ! have jq; then skip "jq is not installed: tests not run"; finish; exit $?; fi

# the real binary of the Rust pass
REAL_BIN=${HOBNIX_REAL_BIN:-}
[ -z "$REAL_BIN" ] || [ -x "$REAL_BIN" ] || { fail "HOBNIX_REAL_BIN is not executable: $REAL_BIN"; REAL_BIN=; }

BIN=$WORK/bin; mkdir -p "$BIN"
cat > "$BIN/date" <<'FAKE'
#!/usr/bin/env bash
if [ "$#" -eq 1 ] && [ "$1" = +%s ]; then echo 1700000000; else exec /usr/bin/env -S PATH=/usr/bin:/bin date "$@"; fi
FAKE
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/systemctl"
printf '#!/usr/bin/env bash\nprintf "%%s\\n" "     1B-blocks" "500000000000"\n' > "$BIN/df"
cat > "$BIN/restic" <<'FAKE'
#!/usr/bin/env bash
case "$*" in
  *" ls "*)   # restic ls <id> <path>: a file of the snapshot prints itself, the settings folder prints the folder and every file below it
    while [ "$1" != ls ]; do shift; done
    case $2 in
      12345678) held="machine.toml machine.nix machine.toml.bak vendor/capabilities.lock" ;;
      abcdef01) held="machine.toml machine.toml.bak" ;;
      *) held="" ;;
    esac
    if [ "$3" = /etc/nixos ]; then
      printf '%s\n' "snapshot $2 of [/etc/nixos] filtered by [/etc/nixos] at 2026-10-20 04:00:01 +0000 UTC):" "" /etc/nixos /etc/nixos/hardware-configuration.nix
      for f in $held; do printf '%s\n' "/etc/nixos/$f"; done
    else
      for f in $held; do [ "$3" != "/etc/nixos/$f" ] || printf '%s\n' "$3"; done
    fi ;;
  *"snapshots --group-by tags --compact"*)
    printf '%s\n' "Snapshots for (tags [shares]):" "ID        Time                 Host    Tags" "abcdef01  2026-10-20 04:00:01  hs      shares" "1 snapshots" ;;
  *snapshots*--json*) echo '[{"short_id":"1234567a","id":"1234567890abcdef","time":"2026-10-21T04:00:02Z","tags":["shares","partial"]},{"short_id":"abcdef01","id":"abcdef0123456789","time":"2026-10-20T04:00:01.5Z","tags":["shares"]}]' ;;
  *find*--json*) echo '[{"snapshot":"abcdef0123456789","matches":[{"path":"/bulk/shares/docs/Rechnung 2025.pdf","type":"file","size":1234}]},{"snapshot":"1234567890abcdef","matches":[{"path":"/bulk/shares/docs/Rechnung 2025.pdf","type":"file","size":1300},{"path":"/bulk/shares/docs/Rechnungen","type":"dir"}]}]' ;;
  *"stats --mode raw-data --json"*) echo '{"total_size":91000000000}' ;;
  *find*) printf '%s\n' "Found matching entries in snapshot abcdef01" "/bulk/shares/docs/Rechnung 2025.pdf" ;;
esac
FAKE
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/hobnix"   # backup-volumes list: no volumes
chmod +x "$BIN"/*
export HOBNIX_BIN=$BIN/hobnix HS_DC=dc1
export PATH=$BIN:$PATH

# fresh: a folder tree and the state of a set-up server (docs and media shares, media left out, one immich folder, two instances)
fresh() {
  rm -rf "$WORK/state" "$WORK/bulk" "$WORK/repo" "$WORK/vault" "${WORK:?}/mnt"
  mkdir -p "$WORK/state" "$WORK/bulk/shares/docs" "$WORK/bulk/shares/media" "$WORK/bulk/sensitive/immich" "$WORK/repo" "$WORK/mnt"
  : > "$WORK/repo/config"
  echo secret > "$WORK/state/restic-password"
  printf 'media\n' > "$WORK/state/backup-off"
  printf 'web\njellyfin\n' > "$WORK/state/backup-instances"
  printf '%s\t%s\n%s\t%s\n' "$WORK/bulk/shares/docs" 5000000 "$WORK/bulk/shares/media" 1200000000000 > "$WORK/state/share-sizes"
  printf 'last_ok=1699990000\nlast_try=1699999000\nstatus=ok\nused_pct=41\nsnapshots=12\nrepo_size=88G\nused_bytes=1000\nsize_bytes=2000\n' > "$WORK/state/backup.state"
}
normalize() { sed "s#$WORK#<WORK>#g"; }
# run_case <name> <backup.sh arguments...>: records or compares stdout, stderr and the exit code
run_case() {
  local name=$1 rc=0 label=${CASE_SUFFIX:-}
  shift
  bash "$SCRIPTS/backup.sh" "$@" > "$WORK/o" 2> "$WORK/e" < /dev/null || rc=$?
  normalize < "$WORK/o" > "$WORK/o.n"; normalize < "$WORK/e" > "$WORK/e.n"; echo "$rc" > "$WORK/r.n"
  if $update && [ -n "$label" ]; then
    pass "$name$label (not recorded)"
  elif $update; then
    mkdir -p "$FIX"
    cp "$WORK/o.n" "$FIX/$name.out"; cp "$WORK/e.n" "$FIX/$name.err"; cp "$WORK/r.n" "$FIX/$name.rc"
    pass "recorded $name (rc $rc)"
  elif [ ! -f "$FIX/$name.out" ]; then fail "$name: no fixture (bash tests/backup-read-golden.sh --update)"
  elif cmp -s "$WORK/o.n" "$FIX/$name.out" && cmp -s "$WORK/e.n" "$FIX/$name.err" && cmp -s "$WORK/r.n" "$FIX/$name.rc"; then pass "$name$label"
  else
    fail "$name$label differs from tests/fixtures/backup-read/$name.*"
    diff "$FIX/$name.out" "$WORK/o.n" | head -n 8; diff "$FIX/$name.err" "$WORK/e.n" | head -n 4; diff "$FIX/$name.rc" "$WORK/r.n" | head -n 2
  fi
}
# both_passes <name> <backup.sh arguments...>: the Bash way back, then the Rust read of the same fixture
both_passes() {
  HOBNIX_BIN=$WORK/no-hobnix run_case "$@"
  if [ -n "$REAL_BIN" ]; then CASE_SUFFIX=" (rust)" HOBNIX_BIN=$REAL_BIN run_case "$@"; fi
}

# status_passes <name>: status twice. The fake hobnix answers nothing for `backup-read stats`, so backup.sh falls back to its jq calls (the Bash way back);
# the Rust pass uses a hobnix that hands only `backup-read` to the real binary (`backup-volumes list` stays the "no volumes" stand-in).
status_passes() {
  run_case "$1" status
  if [ -n "$REAL_BIN" ]; then
    printf '#!/usr/bin/env bash\n[ "${1:-}" = backup-read ] && exec "%s" "$@"\nexit 0\n' "$REAL_BIN" > "$BIN/hobnix-status"; chmod +x "$BIN/hobnix-status"
    CASE_SUFFIX=" (rust)" HOBNIX_BIN=$BIN/hobnix-status run_case "$1" status
  fi
}

echo "-- state"
fresh; both_passes state-plain --state
fresh; printf 'sftp:me@nas:/backup\n' > "$WORK/state/backup-offsite.repo"
printf 'offsite_ok=1699900000\nlast_drill=1699800000\ndrill_ok=1699800000\ndrill_ct_ok=1699700000\ndrill_ct_name=web\ndrill_ct_partial=jellyfin\n' >> "$WORK/state/backup.state"
both_passes state-offsite-drill --state
fresh; printf 'rest:https://bob:hunter2@nas.example:8000/repo\n' > "$WORK/state/backup-offsite.repo"; both_passes state-offsite-masked --state
fresh; rm -rf "$WORK/state"; mkdir -p "$WORK/state"; both_passes state-not-configured --state
fresh; rm "$WORK/state/restic-password"; ln -s "$WORK/vault/secrets/restic-password" "$WORK/state/restic-password"; echo uuid > "$WORK/state/vault-uuid"
both_passes state-vault-locked --state
fresh; HS_BACKUP_NO_MOUNT='' HS_BACKUP_DEV=$WORK/no-disk both_passes state-disk-absent --state
printf '#!/usr/bin/env bash\ncase "$*" in *NextElapseUSecRealtime*) echo "Mon 2026-12-21 04:00:00 UTC" ;; esac\n' > "$BIN/systemctl"
fresh; both_passes state-next --state
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/systemctl"

echo "-- overview and shares"
fresh; both_passes overview --overview
fresh; rm -f "$WORK/state/backup-off" "$WORK/state/backup-instances"; both_passes overview-all-on --overview
fresh; both_passes shares --shares
fresh; rm -f "$WORK/state/backup-off" "$WORK/state/backup-instances"; both_passes shares-all-on --shares
fresh; HS_BACKUP_NEW_SHARES=off both_passes shares-new-off --shares
fresh; HS_BACKUP_NEW_SHARES=off both_passes overview-new-off --overview

echo "-- snapshots"
fresh; both_passes snapshots --snapshots
fresh; both_passes snapshots-host --snapshots host
fresh; both_passes snapshots-bad-tag --snapshots 'bad tag'
fresh; rm "$WORK/state/restic-password"; both_passes snapshots-not-set-up --snapshots

echo "-- find"
fresh; both_passes find-hit --find Rechnung
fresh; both_passes find-no-word --find

# rules: the sizes are those of single files (the size of a folder depends on the file system). The last line without a line end is left out.
export HS_INCUS_ROOT=$WORK/incus
mkdir -p "$WORK/incus/web/rootfs/var/backups"; printf 'data\n' > "$WORK/incus/web/rootfs/var/db"; printf 'dump\n' > "$WORK/incus/web/rootfs/var/backups/hs"
fresh; both_passes rules-none --rules web
fresh; mkdir -p "$WORK/state/backup-rules" "$WORK/state/backup-dump"
printf '# note\ninclude /var/db\ninclude /not there\nexclude *.tmp\n' > "$WORK/state/backup-rules/web"
printf '# database\npg_dumpall\n' > "$WORK/state/backup-dump/web"
both_passes rules-partial --rules web
printf 'include /var/db\nexclude /var/cache\ninclude /lost' > "$WORK/state/backup-rules/web"; printf '# only a note\n\n' > "$WORK/state/backup-dump/web"
both_passes rules-no-line-end --rules web
both_passes rules-bad-name --rules 'a;b'
rm -rf "$WORK/state/backup-rules" "$WORK/state/backup-dump"
unset HS_INCUS_ROOT
fresh; run_case find-plain find Rechnung

echo "-- config (the settings of the host snapshots)"
fresh; both_passes config config
fresh; rm "$WORK/state/restic-password"; both_passes config-not-set-up config

echo "-- status and list"
fresh; status_passes status
fresh; rm "$WORK/state/restic-password"; run_case status-not-set-up status
fresh; rm "$WORK/state/restic-password"; ln -s "$WORK/vault/secrets/restic-password" "$WORK/state/restic-password"; echo uuid > "$WORK/state/vault-uuid"
run_case status-vault-locked status
fresh; sed -i '/^last_ok=/d' "$WORK/state/backup.state"; status_passes status-never
fresh; sed -i 's/^status=ok/status=failed/' "$WORK/state/backup.state"; status_passes status-failed
fresh; run_case list list

echo "-- now --dry-run"
fresh; run_case now-dry-run now --dry-run
fresh; run_case now-dry-run-required now --required --dry-run
fresh; rm "$WORK/state/restic-password"; run_case now-dry-run-not-set-up now --dry-run

finish

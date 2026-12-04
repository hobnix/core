#!/usr/bin/env bash
# hs update, hs rebuild and hs system rollback refuse while a job runs that must not be cut off (ADR 0038 JR19, lib/job-guard.sh),
# before any git or nixos-rebuild call; any other job does not stop them. No root: stand-ins for systemctl, hobnix, git, sudo,
# nixos-rebuild.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_LANG=en HS_PLAIN=1 HS_CALLER=test
BIN=$WORK/bin; mkdir -p "$BIN" "$WORK/jobs"
export HS_LOCKED_MARKER=$WORK/locked HS_FAKE_LOG=$WORK/fake.log HS_JOBS_DIR=$WORK/jobs HS_LOCK=$WORK/lock HS_LOCK_ADMIN=$WORK/admin
for c in nixos-rebuild git sudo; do
  printf '#!/usr/bin/env bash\necho "%s $*" >> "$HS_FAKE_LOG"\n' "$c" > "$BIN/$c"; chmod +x "$BIN/$c"
done
cat > "$BIN/systemctl" <<'EOS'
#!/usr/bin/env bash
case "$1" in
  list-units) [ -n "${FAKE_UNIT:-}" ] && echo "$FAKE_UNIT loaded active running x" ;;
  is-active) echo inactive; exit 3 ;;
esac
exit 0
EOS
cat > "$BIN/hobnix" <<'EOS'
#!/usr/bin/env bash
[ "$1 $2" = "job unsafe" ] || { echo "hobnix: unknown subcommand: $1" >&2; exit 1; }
case "${FAKE_HOBNIX:-none}" in
  none) ;;
  chatty) echo "hobnix: debug: reading the job directory" >&2 ;;
  never) printf 'j1\tpool-add\tnever\n' ;;
  broken) echo "hobnix: cannot read the job directory" >&2; exit 1 ;;
  old) echo "hobnix: usage: hobnix job run <id>" >&2; exit 1 ;;
esac
EOS
chmod +x "$BIN/systemctl" "$BIN/hobnix"
export PATH="$BIN:$PATH" HS_SYSTEMCTL=$BIN/systemctl HOBNIX_BIN=$BIN/hobnix
flock_standin

# runs update, rebuild and rollback; each must be refused naming $1, and nothing may have been called
refused_all() {
  local name=$1 out rc
  : > "$HS_FAKE_LOG"
  for cmd in update rebuild "system rollback"; do
    read -ra words <<<"$cmd"
    script=${words[0]}; args=("${words[@]:1}")
    out=$(bash "$SCRIPTS/$script.sh" "${args[@]}" 2>&1) && rc=0 || rc=$?
    check_eq "$cmd exits 1" 1 "$rc"
    check "$cmd names $name" grep -qF "$name" <<<"$out"
    check "$cmd says it must not be cut off" grep -q "must not be cut off" <<<"$out"
  done
  check_eq "nothing was called" 0 "$(wc -l < "$HS_FAKE_LOG" | tr -d ' ')"
}

echo "-- a parity sync job"
export FAKE_UNIT=hs-job-system-sync-1200.service
refused_all hs-job-system-sync-1200.service
out=$(bash "$SCRIPTS/system-change.sh" plan update 2>&1) && rc=0 || rc=$?
check_eq "plan update exits 1" 1 "$rc"
check "plan: status refused" grep -qx $'status\trefused' <<<"$out"
check "plan: the code" grep -qx $'code\tsystem.job-unsafe' <<<"$out"
check "plan: the reason names it" grep -q $'^reason\t.*hs-job-system-sync-1200.service' <<<"$out"
check_eq "plan: only key<TAB>value lines" "" "$(grep -v $'^[a-z_]*\t' <<<"$out")"

echo "-- a container restart job"
export FAKE_UNIT=hs-job-ct-restart-1200.service
: > "$HS_FAKE_LOG"
for cmd in update rebuild; do
  out=$(bash "$SCRIPTS/$cmd.sh" 2>&1) || true
  check "$cmd is not refused by the guard" bash -c '! grep -q "must not be cut off" <<<"$1"' _ "$out"
done
check "rebuild reaches nixos-rebuild" grep -q "^nixos-rebuild switch" "$HS_FAKE_LOG"
out=$(bash "$SCRIPTS/system.sh" rollback 2>&1) || true
check "rollback is not refused by the guard" bash -c '! grep -q "must not be cut off" <<<"$1"' _ "$out"
unset FAKE_UNIT

echo "-- a line on standard error is no job"
out=$(FAKE_HOBNIX=chatty bash "$SCRIPTS/update.sh" 2>&1) || true
check "update is not refused" bash -c '! grep -q "must not be cut off" <<<"$1"' _ "$out"
out=$(FAKE_HOBNIX=chatty bash "$SCRIPTS/system-change.sh" plan update 2>&1) || true
check "plan update has no job-unsafe code" bash -c '! grep -q "system.job-unsafe" <<<"$1"' _ "$out"

echo "-- a core job in a never step"
FAKE_HOBNIX=never refused_all "core job j1 (pool-add)"

echo "-- the core answer cannot be read"
FAKE_HOBNIX=broken refused_all "could not be read"

echo "-- a hobnix without job unsafe"
: > "$HS_FAKE_LOG"
FAKE_HOBNIX=old bash "$SCRIPTS/rebuild.sh" >/dev/null 2>&1 || true
check "no core job: not refused" grep -q "^nixos-rebuild switch" "$HS_FAKE_LOG"
: > "$WORK/jobs/20261203-120000-x-abcd.details"
printf '{\n  "id": "20261203-120000-x-abcd",\n  "state": "ok"\n}\n' > "$WORK/jobs/20261203-120000-x-abcd.json"
: > "$HS_FAKE_LOG"
out=$(FAKE_HOBNIX=old bash "$SCRIPTS/update.sh" 2>&1) || true
check "an ended core job kept: update is not refused" bash -c '! grep -q "must not be cut off" <<<"$1"' _ "$out"
FAKE_HOBNIX=old bash "$SCRIPTS/rebuild.sh" >/dev/null 2>&1 || true
check "an ended core job kept: rebuild reaches nixos-rebuild" grep -q "^nixos-rebuild switch" "$HS_FAKE_LOG"
printf '{\n  "id": "20261203-120000-x-abcd",\n  "state": "running"\n}\n' > "$WORK/jobs/20261203-120000-x-abcd.json"
FAKE_HOBNIX=old refused_all "could not be read"
rm -f "$WORK/jobs/20261203-120000-x-abcd.json"
FAKE_HOBNIX=old refused_all "could not be read"
rm -f "$WORK/jobs/20261203-120000-x-abcd.details"

echo "-- a pool change at a terminal"
: > "$HS_LOCK_ADMIN"
refused_all "hs manage-pool"
rm -f "$HS_LOCK_ADMIN"

echo "-- jobs-change still warns for the moved list"
cat > "$WORK/jobs.sh" <<'EOS'
#!/usr/bin/env bash
printf 'state\trunning\ndescription\tpool change\n'
EOS
out=$(HS_JOBS=$WORK/jobs.sh bash "$SCRIPTS/jobs-change.sh" plan stop hs-job-pool-x-1.service 2>&1) || true
check "a pool job has the danger line" grep -q $'^danger\t' <<<"$out"
out=$(HS_JOBS=$WORK/jobs.sh bash "$SCRIPTS/jobs-change.sh" plan stop hs-job-ct-restart-1.service 2>&1) || true
check "a container job has none" bash -c '! grep -q $'"'"'^danger\t'"'"' <<<"$1"' _ "$out"

finish

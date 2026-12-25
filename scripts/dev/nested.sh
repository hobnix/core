#!/usr/bin/env bash
# Hobnix-in-Hobnix: boot the installer ISO in a nested Incus VM, install unattended, boot the result, run a smoke check (issue #262,
# docs/adr/0023-nested-test-harness.md). First run on hardware 2026-11-10 (issue #430): both stages passed
# once, on NixOS 26.05 with Incus 7.0.1, after the fixes of that day. Not verified on any other machine.
#
#   scripts/dev/nested.sh run [--iso <file>] [--stage iso|smoke|all|<extra>] [--keep] [--name <vm>]
#   scripts/dev/nested.sh preflight       can this machine run it? (exit 3: no, fall back to `scripts/dev/t vm`)
#   scripts/dev/nested.sh plan [stage]    print the steps without running anything
#   scripts/dev/nested.sh check [stage]   check every `hs` command line of the stages against the repository, without a VM (nested_check.py)
#
# Exit codes: 0 passed, 1 a check failed, 2 usage, 3 cannot run here (no KVM/nested virtualization/incus), 4 harness or Incus error.
# Logs: .work/nested/<run-id>/ (run.log, console-<stage>.log, result-<stage>.json); .work/nested/latest points at the newest run.
# Extra stages (nested_stages.py: rollback, backup, restore, pool, ...) work like smoke: on an installed VM, so --name and the password
# (HS_NESTED_PASSWORD_FILE) are needed. HS_NESTED_DISKS="name=device ..." names the Incus devices of virtual disks a stage may use,
# HS_NESTED_BACKUP_PASS_FILE holds the restic password for the stage restore. Stage upgrade (#435): the VM was installed from the LAST release
# (--iso of that release); HS_NESTED_CANDIDATE is the branch `hs update` goes to, HS_NESTED_UPGRADE_APP an optional app. Not tested on hardware yet.
# Instance lock (ADR 0038 JR32): `run` locks the VM only while one change of it runs; the library is the one of this checkout. Of the console
# only the power off after the install runs under it (the driver's stage poweroff, which cannot be asked for here), until the VM has stopped.
# A busy lock is waited for, up to HS_TESTLAB_LOCK_WAIT seconds (1800), then the step fails (exit 4). The cleanup waits too, also past a
# `timeout` around the run; before it waits it says which VM it is and how to remove it.
# Knobs: HS_NESTED_ISO (default result-iso/iso/homeserver-installer.iso), HS_NESTED_INCUS (the incus command), HS_NESTED_CPU, _MEM, _DISK.
set -uo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
lib="$root/scripts/dev/nested_lib.py"
incus=${HS_NESTED_INCUS:-incus}
py=${HS_PYTHON:-python3}
cmd=${1:-}
[ $# -eq 0 ] || shift

usage() { echo "usage: scripts/dev/nested.sh run [--iso <file>] [--stage iso|smoke|all|<extra>] [--keep] [--name <vm>] | preflight | plan [stage] | check [stage]" >&2; }

case "$cmd" in
  preflight) exec "$py" -I "$lib" preflight ;;
  plan)
    if [ $# -gt 0 ]; then exec "$py" -I "$lib" plan "$1"; fi
    for s in iso poweroff smoke; do echo "== $s"; "$py" -I "$lib" plan "$s" || exit $?; done
    exit 0 ;;
  check) exec "$py" -I "$root/scripts/dev/nested_check.py" "$@" ;;
  run) ;;
  *) usage; exit 2 ;;
esac

# shellcheck source=scripts/lib/ilock.sh
. "$root/scripts/lib/ilock.sh"
HS_INCUS=$incus   # `ict` runs the same program
lock_wait=${HS_TESTLAB_LOCK_WAIT:-1800}; [[ "$lock_wait" =~ ^[0-9]{1,5}$ ]] || lock_wait=1800

iso=${HS_NESTED_ISO:-$root/result-iso/iso/homeserver-installer.iso}
# a build with a version has it in the name (homeserver-installer-v0.1.0.iso): take that one when the plain name is not there
[ -n "${HS_NESTED_ISO:-}" ] || [ -e "$iso" ] || for f in "$root"/result-iso/iso/homeserver-installer-*.iso; do [ -e "$f" ] && iso=$f; done
stage=all; keep=false; vm_name=""
while [ $# -gt 0 ]; do
  case $1 in
    --iso) iso=${2:?}; shift 2 ;;
    --stage) stage=${2:?}; shift 2 ;;
    --keep) keep=true; shift ;;
    --name) vm_name=${2:?}; shift 2 ;;
    *) usage; exit 2 ;;
  esac
done
case $stage in iso|smoke|all) ;; poweroff) usage; exit 2 ;; *) "$py" -I "$lib" plan "$stage" >/dev/null 2>&1 || { usage; exit 2; } ;; esac
# smoke and every extra stage run on an installed VM
installed=false; case $stage in iso|all) ;; *) installed=true ;; esac
[ "$stage" != upgrade ] || [ -n "${HS_NESTED_CANDIDATE:-}" ] || { echo "--stage upgrade needs HS_NESTED_CANDIDATE (the branch to update to) and a VM installed from the LAST release" >&2; exit 2; }
$installed && [ -z "$vm_name" ] && { echo "--stage $stage needs --name <vm> of an installed VM (kept with --keep)" >&2; exit 2; }

runid=$(date +%Y%m%d-%H%M%S)-$$
logdir=$root/.work/nested/$runid
mkdir -p "$logdir" && ln -sfn "$runid" "$root/.work/nested/latest"
# tee ignores TERM: a stopped unit or a `timeout` sends it to every process, and what the cleanup says then must still reach the log
exec > >(trap '' TERM; exec tee -a "$logdir/run.log") 2>&1

echo "== preflight"
"$py" -I "$lib" preflight || { echo "Cannot run nested VMs here: use scripts/dev/t vm (docs/dev-environment.md)."; exit 3; }
if ! $installed; then
  "$py" -I "$lib" iso-check "$iso" || { echo "no usable ISO: build it with scripts/dev/build-iso.sh or pass --iso"; exit 4; }
fi

[ -n "$vm_name" ] || vm_name=hs-nested-$$
# a throwaway password and key for this run only; the password never appears in argv, only in the environment of the driver
HS_NESTED_PASSWORD=$(head -c 18 /dev/urandom | base64 | tr -d '/+=\n'); export HS_NESTED_PASSWORD
if ! $installed; then
  ssh-keygen -q -t ed25519 -N '' -C hs-nested -f "$logdir/key" || { echo "ssh-keygen failed"; exit 4; }
  HS_NESTED_PUBKEY=$(cat "$logdir/key.pub"); export HS_NESTED_PUBKEY
else
  [ -n "${HS_NESTED_PASSWORD_FILE:-}" ] && HS_NESTED_PASSWORD=$(cat "$HS_NESTED_PASSWORD_FILE")
fi
if [ -n "${HS_NESTED_BACKUP_PASS_FILE:-}" ]; then HS_NESTED_BACKUP_PASS=$(cat "$HS_NESTED_BACKUP_PASS_FILE"); export HS_NESTED_BACKUP_PASS; fi
diskargs=(); for d in ${HS_NESTED_DISKS:-}; do diskargs+=(--disk "$d"); done
echo "$HS_NESTED_PASSWORD" > "$logdir/password" && chmod 600 "$logdir/password"

cleanup() {
  if $keep; then echo "kept: $incus delete -f $vm_name (password in $logdir/password)"; return; fi
  local lrc=0 names
  ilock --try --wait 0 "$vm_name" -- ict delete -f "$vm_name" >/dev/null 2>&1 || lrc=$?
  [ "$lrc" = "$ilock_busy_status" ] || return 0
  # Incus answers and does not list it: never made, nothing to wait for
  if names=$("$incus" list -f csv -c n 2>/dev/null) && ! grep -qxF -- "$vm_name" <<<"$names"; then return 0; fi
  # said before the wait: a stop time limit may end the wait, and then nothing more is said
  note "Waiting up to $lock_wait s to delete the VM $vm_name: $ilock_why"
  note "If this wait is cut off, the VM is left. Remove it then with: $incus delete -f $vm_name"
  lrc=0
  ilock --try --wait "$lock_wait" "$vm_name" -- ict delete -f "$vm_name" >/dev/null 2>&1 || lrc=$?
  [ "$lrc" = "$ilock_busy_status" ] || return 0
  warn "$ilock_why"
  warn "The VM $vm_name is left. When that change is done, remove it with: $incus delete -f $vm_name"
}
trap cleanup EXIT

vm_state() { "$incus" list "$vm_name" -f csv -c s 2>/dev/null | head -n1; }
wait_state() {   # wait_state <STATE> <seconds>
  local n=0
  while [ "$(vm_state)" != "$1" ]; do
    n=$((n + 5)); [ "$n" -le "$2" ] || return 1; sleep 5
  done
}
infra() { echo "ERROR: $*"; exit 4; }
change_failed() {   # change_failed <status of `ilock --try`> <text>
  [ "$1" != "$ilock_busy_status" ] || warn "$ilock_why"
  infra "$2"
}

power_off() {   # typed into the console; the change is over when the VM has stopped, so the caller holds the lock until then
  "$py" -I "$lib" drive poweroff --vm "$vm_name" --logdir "$logdir" || return
  wait_state STOPPED 120 || infra "the VM did not power off after the install"
}

rc=0
if ! $installed; then
  echo "== create the VM $vm_name from the ISO"
  ilock --try --wait "$lock_wait" "$vm_name" -- ict init "$vm_name" --empty --vm \
    -c security.secureboot=false -c "limits.cpu=${HS_NESTED_CPU:-2}" -c "limits.memory=${HS_NESTED_MEM:-3GiB}" \
    -d "root,size=${HS_NESTED_DISK:-20GiB}" || change_failed $? "incus init failed"
  ilock --try --wait "$lock_wait" "$vm_name" -- ict config device add "$vm_name" iso disk "source=$iso" boot.priority=10 ||
    change_failed $? "attaching the ISO failed"
  ilock --try --wait "$lock_wait" "$vm_name" -- ict start "$vm_name" || change_failed $? "incus start failed"
  echo "== stage iso: boot check and unattended install"
  "$py" -I "$lib" drive iso --vm "$vm_name" --logdir "$logdir"; rc=$?
  [ "$rc" -eq 0 ] || exit "$rc"
  # The power off is part of stage iso for the caller. Its result is put aside until the VM is off, so that however this ends, also
  # by an exit or a signal, no passing one is left. The name is not result-*: the caller does not collect it.
  rm -f "$logdir/result-poweroff.json"
  mv "$logdir/result-iso.json" "$logdir/iso-result.pending" || infra "the result of the install is missing"
  ilock --try --wait "$lock_wait" "$vm_name" -- power_off || {
    rc=$?
    # a failed check of the power off fails stage iso; without its result the exit code says it
    if [ "$rc" = 1 ]; then [ ! -f "$logdir/result-poweroff.json" ] || cp "$logdir/result-poweroff.json" "$logdir/result-iso.json"; fi
    [ "$rc" != "$ilock_busy_status" ] || change_failed "$rc" "the power off after the install failed (the VM is still running)"
    exit "$rc"
  }
  mv "$logdir/iso-result.pending" "$logdir/result-iso.json"
  ilock --try --wait "$lock_wait" "$vm_name" -- ict config device remove "$vm_name" iso || change_failed $? "detaching the ISO failed"
fi
if [ "$stage" != iso ]; then
  ds=smoke; case $stage in all) ;; smoke) ;; *) ds=$stage ;; esac
  echo "== stage $ds: boot the installed system"
  if [ "$(vm_state)" != RUNNING ]; then
    ilock --try --wait "$lock_wait" "$vm_name" -- ict start "$vm_name" || change_failed $? "incus start failed"
  fi
  "$py" -I "$lib" drive "$ds" --vm "$vm_name" --logdir "$logdir" ${diskargs[@]+"${diskargs[@]}"}; rc=$?
fi
echo "== result: exit $rc (logs: $logdir)"
exit "$rc"

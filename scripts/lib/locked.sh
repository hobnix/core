# shellcheck shell=bash
# storage_locked: true while encrypted storage waits for `hs unlock` (marker /run/hs/storage-locked,
# written by unlock-boot.sh --boot). Never exists on a server without encryption.
# HS_LOCKED_MARKER points tests at another path.
storage_locked() { [ -e "${HS_LOCKED_MARKER:-/run/hs/storage-locked}" ]; }

# The keep-off block of `hs unlock`: after a start of Incus that failed it makes systemd skip the three Incus units
# (scripts/unlock.sh, capabilities/incus/module.nix). HS_RUN_DIR points tests at another folder.
incus_block=${HS_RUN_DIR:-/run/hs}/incus-off
# For what switches the system (rebuild.sh, also for hs update; system rollback): takes the block away, so that the switch can start
# Incus. Only while this run holds the lock over all instances (ilock_hold_for_switch), right before the switch. Needs lib/ui.sh.
incus_unblock_for_switch() {
  [ -e "$incus_block" ] || return 0
  rm -f "$incus_block"
  note "hs unlock had left Incus switched off: the block is removed, so the switch can start it while no other command can change an app."
}

# refuse_if_locked: for commands that rebuild/restart the system. Needs lib/ui.sh (fail exits 1).
refuse_if_locked() {
  if storage_locked; then
    note "A rebuild would restart services while the encrypted disks are closed (Incus would fail)."
    fail "The encrypted storage is locked. Run first: hs unlock"
  fi
}

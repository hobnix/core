#!/usr/bin/env bash
# help: unlock encrypted disks (LUKS) and encrypted ZFS pools after a boot, and start what waits for them
# help.de: entsperrt verschlüsselte Platten (LUKS) und ZFS-Pools nach einem Start und startet, was darauf wartet
# args: [--all | --status | --list | --setup-key | --remove-key | --passphrase-stdin]
# With a vault (hs vault) the order is: the vault first, then every other encrypted disk and ZFS pool, then the
# services. The other disks take the key file kept inside the vault (hs unlock --setup-key) when there is one, else the passphrase typed.
# --list (hs sys encryption list): the encrypted volumes of THIS server as type TAB device TAB state TAB size, no header, plain, read only:
# type vault|luks|zfs; state open|locked|unmanaged (open under another name, e.g. the initrd's); size = bytes of the device (zfs: space used).
# LUKS disks that are not recorded in luks-uuids are other people's and are neither opened nor listed. Test knobs: HS_MAPPER_DIR, HS_SYS_BLOCK.
# At boot nothing is opened: that step and its push messages are in scripts/unlock-boot.sh.
# Incus, and with it the instances, starts under the lock over all instances (ADR 0038 JR25 and JR35): while another command is changing an
# instance, unlock waits up to 60 s, then leaves Incus off, names that command and ends with 0. A start of Incus that failed is followed by
# switching Incus off, behind the block /run/hs/incus-off that keeps systemd from starting it until the next unlock or a reboot. In both cases it asks Incus nothing and starts no winbind (on a server with a domain); the next `hs unlock` starts
# them, also when nothing is left to unlock on a server with encrypted ZFS only (then without a passphrase). While Incus is starting or
# being switched off, Ctrl-C and a hangup do not end unlock. Test knob: HS_UNLOCK_WAIT (the seconds of that wait).
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
# --passphrase-stdin: the passphrase comes as the first line on standard input, plain output (no gum): for tools that unlock over SSH (homeserver-cli)
[ "${1:-}" != --passphrase-stdin ] || export HS_PLAIN=1
here=$(dirname "$0")
. "$here/lib/ui.sh"
. "$here/lib/crypt.sh"
. "$here/lib/dc.sh"
. "$here/lib/vault.sh"
. "$here/lib/event.sh"
. "$here/lib/ilock.sh"
. "$here/lib/locked.sh"

usage() {
  say "usage: hs unlock                 ask for the passphrase, open every encrypted disk, start the services"
  say "       hs unlock --all           also open (and adopt) encrypted disks this server does not know yet"
  say "       hs unlock --status        what is encrypted and whether it is open"
  say "       hs unlock --list          the same for tools: type, device, state, size (tab separated)"
  say "       hs unlock --setup-key     keep the passphrase on this server's OS disk: unlocks at boot by itself"
  say "       hs unlock --remove-key    delete that file again: after a boot, hs unlock is needed"
  say "       hs unlock --passphrase-stdin   the passphrase is the first line on standard input (for tools)"
  exit 1
}

mode=unlock
open_all=false
case "${1:-}" in
  "") ;;
  --all) open_all=true ;;
  --status|--list|--setup-key|--remove-key) mode=${1#--} ;;
  --passphrase-stdin) IFS= read -rs -p "Disk passphrase: " HS_DISK_PASSPHRASE || true; export HS_DISK_PASSPHRASE ;;
  *) usage ;;
esac

# Runs the command while Ctrl-C, a hangup and writing to a terminal that is gone cannot end unlock: systemd goes on with a start it was
# asked for, so the lock has to stay until that start has ended. The signals are ignored, not trapped: what is started here inherits that.
unstoppable() {
  local rc=0
  trap '' INT HUP PIPE
  note "Until the start of Incus has ended, Ctrl-C and a lost SSH connection do not stop hs unlock."
  SPIN_INT_IGNORED=1 "$@" || rc=$?
  # a terminal that went meanwhile refuses this line: the rest is written to nowhere, else the next line would end the run
  note "The start of Incus has ended." 2>/dev/null || exec >/dev/null 2>&1
  trap - INT HUP PIPE
  return "$rc"
}

# While the block ($incus_block, lib/locked.sh) is there, systemd skips every start of the three Incus units (ConditionPathExists,
# capabilities/incus/module.nix). A reboot clears it, and so do a rebuild, an update and a system rollback. Not the marker of the locked
# storage: the disks are open.
incus_not_stopped=""   # why no stop was tried
incus_knows_block() {   # the units systemd has carry the condition: a build from before it would ignore the file
  local guarded   # a name of its own: u is the loop over what waits for the disks, which starts no unit of Incus
  for guarded in incus.service incus.socket incus-startup.service; do
    systemctl cat "$guarded" 2>/dev/null | grep -xF 'ConditionPathExists=!/run/hs/incus-off' >/dev/null || return 1
  done
}

# After a failed start, under the same hold of the lock: switch Incus off, so that no request wakes it later without the lock. First the
# block. Without it nothing is stopped: while the first stop runs (up to 30 s) the socket takes a waiting request, systemd wakes the daemon
# after it, the daemon starts the instances without the lock, and the second stop would then end every one of them. With it that start is
# skipped (systemd checks the condition when the start runs, after the stop). Then the order is fixed, one call each, and the second only
# after the first worked:
#   1. incus.service alone. The daemon ends and the instances it started keep running (SIGTERM, the unit's KillMode=process). It also ends
#      the unit's own restart after a failure (Restart=on-failure).
#   2. incus.socket. systemd stops incus-startup.service with it (it requires the socket), whose stop runs `incusd shutdown`, which stops
#      every instance, only while incus.service is active. So never both in one call, and not this one after a failed first stop.
incus_switch_off() {
  if ! incus_knows_block; then
    incus_not_stopped="The Incus units of this system do not know the block yet (an older build), so nothing was stopped. Run hs rebuild."
    return 1
  fi
  if ! { : > "${incus_block:?}"; } 2>/dev/null; then
    incus_not_stopped="The block $incus_block could not be written, so nothing was stopped."
    return 1
  fi
  ilock_all -- spin "Stop the Incus service" systemctl stop incus.service || return 1
  ilock_all -- spin "Stop the Incus socket" systemctl stop incus.socket || return 1
  systemctl reset-failed incus.service incus.socket incus-startup.service 2>/dev/null || true
}

incus_switched_off=false
incus_start_or_off() {   # incus_start_or_off <command that starts Incus...>: its status; a failure switches Incus off. Call under the lock
  local rc=0
  # the block of an earlier switch-off goes first: with it systemd would skip the start and still report success. Then the "failed" states
  # that a locked boot or a failed start can have left, so the units can start and nothing stays red
  if rm -f "$incus_block"; then
    systemctl reset-failed incus.service incus.socket incus-startup.service 2>/dev/null || true
    "$@" || rc=$?
  else
    rc=1
  fi
  [ "$rc" != 0 ] || return 0
  ! incus_switch_off || incus_switched_off=true
  return "$rc"
}

incus_up() { systemctl is-active --quiet incus.service && systemctl is-active --quiet incus-startup.service; }

# What waits for the disks (written by configuration.nix)
unlock_units() { cat "${HS_UNLOCK_UNITS:-/etc/hs/unlock-units}" 2>/dev/null || true; }
incus_waits() { [[ " $(unlock_units) " == *" incus.service "* ]] && ! incus_up; }   # Incus is one of them and does not run
# There is an encrypted ZFS root (a dataset that is its own encryption root; without encryption that column is "-")
zfs_encrypted() { zfs list -H -o name,encryptionroot,keystatus 2>/dev/null | awk -F'\t' '$1 == $2 { f = 1 } END { exit !f }'; }

# Starting the Incus daemon also starts the instances, so all of it is one call under the lock over all instances. Starting a unit that runs
# changes nothing, so when both run there is nothing to lock. When the lock stays with another command, or the start fails, incus_off says
# so and nothing here asks Incus afterwards: a client could start the daemon, and with it the instances, without the lock. systemctl only
# asks systemd to start or stop the units: no process that stays gets the lock.
start_incus() {
  local rc=0
  if incus_up; then
    # a block left by a stop that failed would make systemd skip the next restart of Incus
    [ ! -e "$incus_block" ] || ilock_all --wait 0 --try -- rm -f "$incus_block" || true
    note "Incus is running already."
    return 0
  fi
  local -x ilock_what="hs unlock"   # the name a refused command reads
  ilock_all --wait "${HS_UNLOCK_WAIT:-60}" --try -- \
    unstoppable incus_start_or_off \
    spin "Start Incus and the instances set to start at boot" systemctl start incus.service incus-startup.service || rc=$?
  if [ "$rc" = 0 ]; then
    note "Instances with start at boot on start, and so do those that were running before; stopped ones without the flag stay stopped."
    return 0
  fi
  # web-serve.py (parse_unlock) reads these two warn lines
  if [ "$rc" = "${ilock_busy_status:?}" ] && [ -n "$ilock_why" ]; then
    incus_off="Incus and the instances were not started: $ilock_why"
    incus_last="Incus and the instances are not started."
    incus_then="Then run hs unlock on the server."
    warn "$incus_off"
  elif $incus_switched_off; then
    incus_off="The start of Incus failed. Incus is switched off."
    incus_last=$incus_off
    incus_then="Apps that had already started keep running. While Incus is off, a shutdown does not stop them cleanly: run hs unlock on the server again before one."
    warn "$incus_off"
    note "journalctl -u incus shows why."
    note "Apps that had already started keep running."
    note "While Incus is off, shutting the server down does not stop them cleanly: run hs unlock again before a shutdown."
    note "systemd skips every start of Incus until the next hs unlock, an update, rebuild or system rollback, or a reboot."
  else
    incus_off="The start of Incus failed. Switching Incus off failed too: it may still start."
    incus_last=$incus_off
    incus_then="Run hs unlock on the server again, and before a shutdown."
    warn "$incus_off"
    [ -z "$incus_not_stopped" ] || note "$incus_not_stopped"
    note "journalctl -u incus shows why."
  fi
  next_step "hs unlock"
}

incus_off="" incus_last="" incus_then=""   # set when Incus was not started
start_units() {
  local u units
  units=$(unlock_units)
  # Order matters: the domain controller is an instance (dc1) that starts with the others. winbind started before it answers made every user and
  # group lookup, `sudo` included, wait for an RPC timeout for the first minutes. So: everything except Samba, then the instances, then wait
  # for the domain controller, then Samba.
  for u in $units; do
    case "$u" in samba-*|incus.service|incus.socket|incus-startup.service) continue ;; esac
    spin "$(t 'Start %s' "$u")" systemctl start "$u" || true
  done
  case " $units " in *" incus.service "*) start_incus ;; esac
  if [ -z "$incus_off" ]; then
    case " $units " in *" samba-winbindd.service "*) SPIN_SOFT=1 spin "Wait for the domain controller" wait_dc || true ;; esac
  fi
  for u in $units; do
    case "$u" in samba-*) ;; *) continue ;; esac
    # Without asking Incus nobody can say where the controller is, so on every server with a domain winbind waits (ADR 0038 JR35)
    if [ "$u" = samba-winbindd.service ] && [ -n "$incus_off" ]; then
      warn "samba-winbindd is not started: without its domain controller every user lookup would wait. The next hs unlock starts it, after Incus."
      continue
    fi
    spin "$(t 'Start %s' "$u")" systemctl start "$u" || true
  done
}

# Wait (one try a second, HS_DC_WAIT tries, 90 by default) until the domain controller answers on the SMB port. Nothing to wait for when it is
# not an instance of this server. HS_DC (else lib/dc.sh), HS_INCUS and HS_DC_PROBE (a command that gets the address, tests) as elsewhere.
wait_dc() {
  local dc inc=${HS_INCUS:-incus} ip i
  dc=$(dc_name)
  "$inc" info "$dc" >/dev/null 2>&1 || return 0
  for i in $(seq 1 "${HS_DC_WAIT:-90}"); do
    ip=$("$inc" list "$dc" -c 4 --format csv 2>/dev/null | grep -oE '[0-9]+(\.[0-9]+){3}' | head -n1 || true)
    if [ -n "$ip" ]; then
      if [ -n "${HS_DC_PROBE:-}" ]; then $HS_DC_PROBE "$ip" && return 0
      elif timeout 2 bash -c "exec 3<>/dev/tcp/$ip/445" 2>/dev/null; then return 0; fi
    fi
    sleep "${HS_DC_SLEEP:-1}"
  done
  warn "$(t 'The domain controller %s did not answer in time.' "$dc")" >&2
  return 1
}

cmd_status() {
  local d u state n=0 locked=0 rows="" r e k
  while read -r d; do
    u=$(cryptsetup luksUUID "$d" 2>/dev/null) || continue
    if crypt_is_vault "$d"; then
      # the vault has its own name (hs-vault) and is open when it is mounted
      if vault_is_open; then state=open; else state=LOCKED; locked=1; fi
      rows+="VAULT"$'\t'"$d"$'\t'"$state"$'\n'
      n=$((n + 1))
      continue
    fi
    if [ -e "/dev/mapper/$(luks_name "$d")" ]; then state=open; else state=LOCKED; fi
    # open under another name (the system disk, opened by the initrd as cryptroot): not ours to unlock, not locked
    if [ "$state" = LOCKED ] && luks_in_use "$d"; then state="open (in use, not managed by hs unlock)"
    else crypt_known_uuid "$u" || state="$state (not yet of this server)"; fi
    [ "$state" != LOCKED ] || locked=1
    rows+="LUKS"$'\t'"$d"$'\t'"$state"$'\n'
    n=$((n + 1))
  done < <(luks_devices)
  # encrypted ZFS pools: every encryption root with its key state (open = key loaded)
  if command -v zfs >/dev/null 2>&1; then
    while IFS=$'\t' read -r r e k; do
      [ -n "$r" ] && [ "$r" = "$e" ] || continue
      if [ "$k" = unavailable ]; then state=LOCKED; locked=1; else state=open; fi
      rows+="ZFS"$'\t'"$r"$'\t'"$state"$'\n'
      n=$((n + 1))
    done < <(zfs list -H -o name,encryptionroot,keystatus 2>/dev/null || true)
  fi
  if [ "$n" -eq 0 ]; then
    line "Nothing encrypted found."
  else
    if [ "$locked" = 1 ]; then status_line "Encrypted storage" "locked" bad; else status_line "Encrypted storage" "open" ok; fi
    { thead 'Type' 'Device' 'State'; printf '%s' "$rows"; } | table
  fi
  if vault_configured; then
    if [ -f "$crypt_keyfile" ]; then line "Key file: yes (in the vault, for the other disks)"
    elif [ -L "$crypt_keyfile" ]; then line "Key file: in the vault, which is closed (hs unlock)"
    else line "Key file: no (the other disks take the passphrase)"; fi
  elif [ -f "$crypt_keyfile" ]; then line "Key file: yes (unlocks at boot by itself)"; else line "Key file: no (after a boot: hs unlock)"; fi
  if [ -e "$crypt_locked" ]; then line "Services waiting: yes"; else line "Services waiting: no"; fi
  if [ "$locked" = 1 ] || [ -e "$crypt_locked" ]; then next_step "hs unlock"; fi
}

cmd_list() {
  local d u state sz type mp=${HS_MAPPER_DIR:-/dev/mapper} r e k used
  while read -r d; do
    u=$(cryptsetup luksUUID "$d" 2>/dev/null) || continue
    if crypt_is_vault "$d"; then
      type=vault
      if vault_is_open; then state=open; else state=locked; fi
    elif crypt_known_uuid "$u"; then
      type=luks
      if [ -e "$mp/$(luks_name "$d")" ]; then state=open; else state=locked; fi
      [ "$state" != locked ] || ! luks_in_use "$d" || state=unmanaged
    else
      continue
    fi
    sz=$(lsblk -bdn -o SIZE "$d" 2>/dev/null | tr -d ' ') || sz=""
    printf '%s	%s	%s	%s
' "$type" "$d" "$state" "${sz:--}"
  done < <(luks_devices)
  if command -v zfs >/dev/null 2>&1; then
    while IFS=$'	' read -r r e k used; do
      [ -n "$r" ] && [ "$r" = "$e" ] || continue
      if [ "$k" = unavailable ]; then state=locked; else state=open; fi
      printf 'zfs	%s	%s	%s
' "$r" "$state" "${used:--}"
    done < <(zfs list -H -p -o name,encryptionroot,keystatus,used 2>/dev/null || true)
  fi
}

cmd_setup_key() {
  local a
  step "Key file for the boot"
  if vault_configured && ! vault_is_open; then fail "$(vault_locked_note)"; fi
  if [ -f "$crypt_keyfile" ]; then confirm "A key file exists. Replace it?" || exit 0; fi
  crypt_pass=""
  a=$(ask_secret "Disk passphrase:")
  [ -n "$a" ] || fail "Empty passphrase."
  crypt_pass=$a
  crypt_verify || fail "That is not the passphrase of the encrypted disks."
  mkdir -p "$crypt_state"
  if vault_configured; then
    # the key file lives inside the vault: the plain system disk alone does not help anybody
    rm -f "$crypt_keyfile"
    ( umask 077; printf %s "$crypt_pass" > "$vault_dir/secrets/disk-key" )
    chmod 0400 "$vault_dir/secrets/disk-key"
    ln -sfn "$vault_dir/secrets/disk-key" "$crypt_keyfile"
    ok "$(t 'Saved in %s (inside the vault).' "$vault_dir/secrets/disk-key")"
    note "hs unlock opens the vault with the passphrase and the other disks with this file."
    return 0
  fi
  ( umask 077; printf %s "$crypt_pass" > "$crypt_keyfile" )
  chmod 0400 "$crypt_keyfile"
  ok "$(t 'Saved in %s (root only).' "$crypt_keyfile")"
  warn "Anyone who has this server's OS disk can now unlock the data disks. The data disks alone stay locked."
}

open_encrypted() {   # ask for the passphrase and open what is encrypted; it ends the command when something stays locked
  crypt_get_pass || fail "No passphrase."
  if vault_configured; then
    # 1. the vault, with the passphrase typed
    if ! vault_is_open; then vault_open || fail "The vault did not open."; ok "Vault open."; fi
    # 2. the others: the key file inside the vault when there is one, else the same passphrase
    if [ -f "$vault_dir/secrets/disk-key" ]; then crypt_pass=$(cat "$vault_dir/secrets/disk-key"); fi
  fi
  # Only disks this server knows (luks-uuids, the vault) are opened and recorded. A server that knows none yet (first setup, a rebuilt
  # server without its state) or --all opens every disk the passphrase fits; a foreign or old system disk is never taken in by accident.
  local scope=known
  if $open_all || { [ ! -s "$crypt_uuids" ] && ! vault_configured; }; then scope=all; fi
  crypt_unlock_all "$scope"
  if [ -n "$crypt_unknown" ]; then note "$(t 'Not opened (this server does not know them; hs unlock --all opens them too): %s' "${crypt_unknown% }")"; fi
  if [ "$crypt_opened" -gt 0 ]; then ok "$(t '%s disk(s) opened' "$crypt_opened")"; fi
  if [ "$crypt_skipped" -gt 0 ]; then warn "$(t '%s encrypted disk(s) did not accept the passphrase (other keys are left alone)' "$crypt_skipped")"; fi
  if [ "$crypt_opened" -eq 0 ] && { [ "$crypt_skipped" -gt 0 ] || crypt_is_locked; }; then fail "The passphrase opens nothing."; fi
  udevadm settle 2>/dev/null || true
  if crypt_is_locked; then fail "$(t 'Still locked: %s' "$(crypt_locked_devices | tr '\n' ' ') $(zfs_locked | tr '\n' ' ')")"; fi
}

cmd_unlock() {
  step "Unlocking encrypted storage"
  local found
  # every LUKS device, open or not, and every encrypted ZFS pool that is still locked
  found=$( { luks_devices; zfs_locked; } | wc -l)
  if [ "$found" -gt 0 ]; then
    open_encrypted
  else
    # With encrypted ZFS pools only, nothing is left here once they are open: a second run is then for Incus, and no passphrase is needed.
    # Without any encryption there never was something to unlock. While the storage is marked locked (a boot with a recorded disk that is
    # not plugged in, for one) not everything is open, so this run is not that one and the marker stays
    { [ ! -e "$crypt_locked" ] && zfs_encrypted && incus_waits; } || { note "No encrypted disk or pool found."; exit 0; }
    # a configured vault that is not open has no device here (nothing LUKS was found): what needs it must not start
    if vault_configured && ! vault_is_open; then fail "$(vault_locked_note)"; fi
    note "Nothing is left to unlock, but Incus is not running."
  fi
  mkdir -p "$crypt_run"
  rm -f "$crypt_locked"
  start_units
  if [ -n "$incus_off" ]; then ok "Unlocked: the disks are open. $incus_last"; else ok "Unlocked."; fi
  # live state: refill the topics that were skipped while locked
  if [ -f "$here/lib/live.sh" ]; then . "$here/lib/live.sh"; live_refresh --all >/dev/null 2>&1 || true; fi
  event_emit unlock.done storage "Encrypted storage is unlocked"
  # tell the owner (low priority: it also shows when somebody else unlocked; default when Incus was not started); never makes the unlock fail
  local said="The vault and the encrypted disks are open, services are starting." priority=low
  if [ -n "$incus_off" ]; then
    said="The vault and the encrypted disks are open. $incus_off $incus_then"
    priority=default
  fi
  bash "$here/notify.sh" --category ok "$(hostname): unlocked" "$said" "$priority" || true
}

cmd_remove_key() {
  step "Key file for the boot"
  if [ -L "$crypt_keyfile" ]; then
    # the file itself is inside the vault
    vault_is_open || fail "$(vault_locked_note)"
    rm -f "$(readlink "$crypt_keyfile")"
  fi
  rm -f "$crypt_keyfile"
  ok "Key file removed. After a boot, run hs unlock."
}

# test hook: only start the units (the order of start_units is what tests/unlock-order.sh checks)
[ -z "${HS_TEST_START_UNITS:-}" ] || { start_units; exit 0; }

case "$mode" in
  status)     cmd_status ;;
  list)       cmd_list ;;
  setup-key)  cmd_setup_key ;;
  remove-key) cmd_remove_key ;;
  unlock)     cmd_unlock ;;
esac

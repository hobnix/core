#!/usr/bin/env bash
# help: what runs by itself while encrypted storage waits for `hs unlock`: the boot step and the repeated push message
# help.de: was von selbst läuft, solange der verschlüsselte Speicher auf `hs unlock` wartet: der Schritt beim Start und die wiederholte Push-Nachricht
# args: --boot | --alarm
# The scripts of hs-unlock.service (--boot) and hs-unlock-alarm.service (--alarm). A script of its own and not a part of unlock.sh:
# `hs unlock` waits for the instance lock, and no script that a switch starts may (scripts/dev/switch_units.py, ADR 0038 JR30).
# At boot nothing is opened: a closed vault only writes the "storage is locked" marker and sends the push message.
set -euo pipefail
here=$(dirname "$0")
. "$here/lib/ui.sh"
. "$here/lib/crypt.sh"
. "$here/lib/vault.sh"
. "$here/lib/event.sh"

usage() {
  say "usage: hs sys unlock boot      at boot (hs-unlock.service)"
  say "       hs sys unlock alarm     send the \"unlock needed\" push message until it arrives (hs-unlock-alarm.service)"
  exit 1
}

# The push message: the server is not usable until someone unlocks (not translated: push messages never are)
unlock_message=$'**The server restarted.** Backups, containers, shares and Samba stay stopped until the vault is unlocked.

Log in and run `hs unlock` (or `homeserver unlock` from your PC).'

# hs-unlock-alarm.service (after the network is up): the boot message above may have been sent before the network
# existed. While the "storage is locked" marker is there, send it again every HS_ALARM_WAIT seconds (15) until the push
# arrives, at most HS_ALARM_TRIES times (40, ten minutes); stop as soon as someone unlocks. The health check goes on
# reminding once a day.
cmd_alarm() {
  for _ in $(seq 1 "${HS_ALARM_TRIES:-40}"); do
    [ -e "${crypt_locked:?}" ] || exit 0
    HS_NOTIFY_STRICT=1 bash "$here/notify.sh" --category lock "$(hostname): unlock needed" "$unlock_message" urgent && exit 0
    sleep "${HS_ALARM_WAIT:-15}"
  done
  exit 0
}

cmd_boot() {
  mkdir -p "${crypt_run:?}"
  # A vault that is closed: everything that needs a secret waits for hs unlock; nothing else is opened (the key file is inside the vault)
  if vault_configured && ! vault_is_open; then
    touch "${crypt_locked:?}"
    warn "Encrypted storage is locked: waiting for hs unlock."
    event_emit unlock.needed storage "Encrypted storage is locked"
    bash "$here/notify.sh" --category lock "$(hostname): unlock needed" "$unlock_message" urgent || true
    exit 0
  fi
  # Nothing of ours is encrypted: nothing to do, and nothing may wait
  if ! vault_configured && [ ! -s "${crypt_uuids:?}" ] && [ -z "$(zfs_locked)" ]; then rm -f "${crypt_locked:?}"; exit 0; fi
  if [ -f "${crypt_keyfile:?}" ] && crypt_get_pass; then crypt_unlock_all known; fi
  if crypt_is_locked; then
    touch "${crypt_locked:?}"
    warn "Encrypted storage is locked: waiting for hs unlock."
    event_emit unlock.needed storage "Encrypted storage is locked"
    bash "$here/notify.sh" --category lock "$(hostname): unlock needed" "$unlock_message" urgent || true
  else
    rm -f "${crypt_locked:?}"
  fi
  exit 0
}

case "${1:-}" in
  --boot)  cmd_boot ;;
  --alarm) cmd_alarm ;;
  *)       usage ;;
esac

#!/usr/bin/env bash
# help: pin the current MAC of containers (all, or the ones given)
# help.de: nagelt die aktuelle MAC-Adresse von Containern fest (alle, oder die angegebenen)
# args: [name...]
# Only an instance whose MAC still has to be pinned is locked, one at a time (lib/ilock.sh, ADR 0038 JR38): it is read without a lock
# and read again under it. A busy one never stops the others; at the end the run fails and names each. Only a timer waits for them,
# 30 minutes for the whole run.
set -euo pipefail
. "$(dirname "$0")/lib/ui.sh"
# shellcheck source=scripts/lib/ilock.sh
. "$(dirname "$0")/lib/ilock.sh"
refuse_terminal() { [ -n "${HS_CALLER:-}" ] || fail "$1"; }   # refuse_code: on the terminal a failure, else the lines for the interface

if [ $# -eq 0 ]; then
  mapfile -t targets < <(incus list -c n -f csv)
else
  targets=("$@")
fi

[ ${#targets[@]} -gt 0 ] && [ -n "${targets[0]}" ] || { note "There are no instances yet. Make one with: hs ct add <name>"; exit 0; }
new=0
busy=()
declare -A why=()
may_wait=true

# 0: it has to be pinned, with the MAC in $mac. 1: nothing to do, and it is said why
to_pin() {   # to_pin <instance>
  local pinned
  # Once pinned, Incus drops the volatile key and keeps the MAC on the device
  pinned=$(incus config device get "$1" eth0 hwaddr 2>/dev/null || true)
  if [ -n "$pinned" ]; then
    note "$(t '%s: %s (already pinned)' "$1" "$pinned")"
    return 1
  fi
  mac=$(incus config get "$1" volatile.eth0.hwaddr) || exit 1   # exit: set -e is off where this function is asked
  if [ -z "$mac" ]; then
    warn "$(t '%s: no MAC yet (never started?), skipped' "$1")"
    return 1
  fi
}

# under the lock of the instance: read again, because another command may have changed it since the first look
pin_one() {   # pin_one <instance>
  to_pin "$1" || return 0
  # eth0 from a profile needs `override`, a local eth0 needs `set`
  # asked first, outside the redirect below: only what Incus says is thrown away, a refusal (the lock is not held) keeps its text
  ilock_require config device set "$1" eth0 hwaddr="$mac"
  if ! ict config device override "$1" eth0 hwaddr="$mac" >/dev/null 2>&1 &&
     ! ict config device set "$1" eth0 hwaddr="$mac" >/dev/null 2>&1; then
    # the network card of a running VM can't be changed
    warn "$(t '%s: could not pin the MAC while it runs. Stop it (incus stop %s), run hs mac %s, start it again.' "$1" "$1" "$1")"
    return 0
  fi
  ok "$(t '%s: %s pinned' "$1" "$mac")"
  new=$((new + 1))
}

# one attempt without waiting: a busy instance is kept in `busy`; during a pool change a timer leaves it to its next run (JR14)
pin_or_keep() {   # pin_or_keep <instance>
  if ilock --wait 0 --try "$1" -- pin_one "$1"; then return 0; fi
  if $ilock_skip; then
    note "$(t '%s: a pool change is running, so it is not pinned this time.' "$1")"
    return 0
  fi
  if $ilock_late; then may_wait=false; fi
  busy+=("$1")
  why[$1]=$ilock_why
}

# what keeps the busy ones busy, each sentence once: while all instances are held, every instance has the same one
busy_reasons() {
  local c reasons=""
  for c in "${busy[@]}"; do
    [[ $reasons == *"${why[$c]}"* ]] || reasons+="${reasons:+ }${why[$c]}"
  done
  printf '%s' "$reasons"
}

for c in "${targets[@]}"; do
  to_pin "$c" || continue
  pin_or_keep "$c"
done

# one limit for the whole run, not one for each busy instance. A run that holds an instance lock of its caller waits for no other (JR31)
if [ "${HS_CALLER:-}" = timer ] && [ ${#busy[@]} -gt 0 ] && $may_wait; then
  note "$(t 'Waiting: %s' "$(busy_reasons)")"
  deadline=$((SECONDS + ilock_timer_wait))
  while [ ${#busy[@]} -gt 0 ] && [ "$SECONDS" -lt "$deadline" ]; do
    sleep 1
    again=("${busy[@]}")
    busy=()
    for c in "${again[@]}"; do pin_or_keep "$c"; done
  done
fi

if [ "$new" -gt 0 ]; then
  note "Give each new one a fixed IP: hs net ip <name> set, or in UniFi under Client Devices."
fi

if [ ${#busy[@]} -gt 0 ]; then
  refuse_code instance.busy "$(busy_reasons)"
fi

#!/usr/bin/env bash
# How systemd's OnFailure= sends the failure push of a core job (ADR 0038 JR23, #1339), checked with the flags the core starts its units
# with (--no-block --collect --property=Type=exec). Plain systemd-run and a test template that writes the failed unit's name to a file in
# place of hs-notify-failure@. The five checks:
#   1. a unit that exits non-zero pushes once, though --collect unloads it
#   2. a unit that exits 0 does not push
#   3. a unit stopped by systemctl stop (SIGTERM: the cancel route) does not push
#   4. a unit killed by SIGKILL (a crash) pushes once
#   5. a start whose OnFailure= names a unit that does not exist still starts, and the unit ends
# Needs root and a running systemd (a VM, or WSL with systemd).
set -uo pipefail
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
need_root
if ! have systemd-run || [ ! -d /run/systemd/system ]; then skip "no running systemd (systemd-run, /run/systemd/system)"; finish; exit $?; fi

rand() { od -An -N4 -tx4 /dev/urandom | tr -d ' \n'; }
id=$(rand)
PUSH=hs-push-test-$id
TEMPLATE=/run/systemd/system/$PUSH@.service
UNITS=()
stop_units() {
  local u
  for u in "${UNITS[@]+"${UNITS[@]}"}"; do
    systemctl stop "$u" "$PUSH@$u.service" >/dev/null 2>&1
    systemctl reset-failed "$u" "$PUSH@$u.service" >/dev/null 2>&1
  done
  rm -f "$TEMPLATE"
  systemctl daemon-reload >/dev/null 2>&1
  cleanup
}
trap stop_units EXIT

# the stand-in of hs-notify-failure@: %i is the name of the failed unit, as there; $$ is a literal $ for systemd
: > "$WORK/pushes"
printf '%s\n' '[Service]' 'Type=oneshot' "ExecStart=/bin/sh -c 'echo \"\$\$1\" >> $WORK/pushes' sh %i" > "$TEMPLATE"
systemctl daemon-reload

start() {   # start <case> <push template> <command...>: starts hs-push-test-<id>-<case> as the core starts a job; its name goes to $unit
  local case=$1 push=$2; shift 2
  unit=$PUSH-$case; UNITS+=("$unit")
  systemd-run --unit="$unit" --no-block --collect --property=Type=exec --property=OnFailure="$push@$unit.service" -- "$@" \
    >"$WORK/run-$case.log" 2>&1
}
ended() {   # ended <unit>: waits up to 15 s for the unit to be gone or inactive, then 2 s more for its push
  local state
  for _ in $(seq 1 30); do
    state=$(systemctl show -p ActiveState --value "$1" 2>/dev/null)
    case $state in inactive|failed|"") sleep 2; return 0 ;; esac
    sleep 0.5
  done
  return 1
}
pushes() { grep -cxF -- "$1.service" "$WORK/pushes"; }   # pushes <unit>: how many pushes named it
running() {   # running <unit>: waits up to 5 s for the unit to run
  for _ in $(seq 1 10); do
    [ "$(systemctl show -p ActiveState --value "$1" 2>/dev/null)" = active ] && return 0
    sleep 0.5
  done
  return 1
}

# check 1: a failure pushes, though the unit is collected
start false "$PUSH" /bin/false
check "1: /bin/false ends" ended "$unit"
check_eq "1: /bin/false pushes once" 1 "$(pushes "$unit")"
check_eq "1: the unit is collected, the push still came" not-found "$(systemctl show -p LoadState --value "$unit" 2>/dev/null)"

# check 2: a clean end does not push
start true "$PUSH" /bin/true
check "2: /bin/true ends" ended "$unit"
check_eq "2: /bin/true does not push" 0 "$(pushes "$unit")"

# check 3: a stop by SIGTERM is no failure (the cancel route)
start stop "$PUSH" /bin/sleep 30
check "3: the unit runs" running "$unit"
systemctl stop "$unit" >/dev/null 2>&1
check "3: the stopped unit ends" ended "$unit"
check_eq "3: a stop by SIGTERM does not push" 0 "$(pushes "$unit")"

# check 4: a crash pushes
start kill "$PUSH" /bin/sleep 30
check "4: the unit runs" running "$unit"
systemctl kill -s KILL "$unit" >/dev/null 2>&1
check "4: the killed unit ends" ended "$unit"
check_eq "4: a kill by SIGKILL pushes once" 1 "$(pushes "$unit")"

# check 5: a server without the push unit still starts jobs
start none "hs-push-none-$id" /bin/false; rc=$?
check_eq "5: systemd-run starts a unit whose OnFailure= does not exist" 0 "$rc"
check "5: the unit ends" ended "$unit"

finish

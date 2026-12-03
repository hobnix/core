#!/usr/bin/env bash
# How systemd's LoadCredential= hands a password to a job unit (ADR 0038 JR16, ADR 0034 open point 4), checked before code uses it (#1339).
# Plain systemd-run and a test value, never a real secret; the value is only written with the printf builtin and searched for with grep -f,
# so it is in no argument list and no environment. The four checks:
#   1. the unit keeps its copy after the original is removed right after systemd-run (without --no-block) returns
#   2. a start that fails leaves nothing: the starter removes the original, systemd keeps no copy, and a unit that ended has none either
#   3. whether swap can put the unit's copy on disk (ramfs, or tmpfs with noswap, cannot be paged out)
#   4. nothing shows the value: systemctl show, systemctl cat, the journal of the unit, the systemd-run arguments; the unit file names the path
# Needs root and a running systemd (a VM, or WSL with systemd).
set -uo pipefail
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
need_root
if ! have systemd-run || [ ! -d /run/systemd/system ]; then skip "no running systemd (systemd-run, /run/systemd/system)"; finish; exit $?; fi

rand() { od -An -N4 -tx4 /dev/urandom | tr -d ' \n'; }
id=$(rand)
STAGE=/run/hs/credentials
made_stage=false
[ -d "$STAGE" ] || { mkdir -p "$STAGE" && chmod 0700 "$STAGE" && made_stage=true; }
UNITS=()
stop_units() {
  local u
  for u in "${UNITS[@]+"${UNITS[@]}"}"; do systemctl stop "$u" >/dev/null 2>&1; systemctl reset-failed "$u" >/dev/null 2>&1; done
  rm -f "$STAGE"/t."$id".*
  ! $made_stage || rmdir "$STAGE" 2>/dev/null
  cleanup
}
trap stop_units EXIT

# the test value: in a 0600 file only; $WORK/expect is the copy the checks compare with, $WORK/pattern the one grep searches for
(umask 077; printf 'hs-test-value-%s-%s' "$id" "$(rand)" > "$WORK/expect"; cp "$WORK/expect" "$WORK/pattern")
stage() {   # stage <name>: a 0600 file in memory under $STAGE, as the starter writes it; prints its path
  local f=$STAGE/t.$id.$1
  (umask 077; cp "$WORK/expect" "$f")
  echo "$f"
}
lacks_value() { ! grep -qFf "$WORK/pattern" "$@"; }   # lacks_value <file...>: the value is in none of them
check_state() { [ "$(systemctl show -p ActiveState --value "$1" 2>/dev/null)" = "$2" ]; }   # check_state <unit> <state>
inactive() {   # inactive <unit>: waits up to 15 s for the unit to end
  for _ in $(seq 1 30); do
    case $(systemctl show -p ActiveState --value "$1" 2>/dev/null) in inactive|failed) return 0 ;; esac
    sleep 0.5
  done
  return 1
}

# check 1: the copy outlives the original
# A job with credentials starts without --no-block: with it, the original removed right after systemd-run returns ends the unit with 243/CREDENTIALS (systemd 257).
unit=hs-cred-test-$id-start; UNITS+=("$unit")
f=$(stage start); out=$WORK/out
args=(--unit="$unit" --property=LoadCredential=pw:"$f" --property=Type=exec)
args+=(-- /bin/sh -c "sleep 3; cat \"\$CREDENTIALS_DIRECTORY/pw\" > \"$out\"")
printf '%s\n' "${args[@]}" > "$WORK/args"
systemd-run "${args[@]}" >"$WORK/run.log" 2>&1; rc=$?
rm -f "$f"
check_eq "1: systemd-run starts the unit" 0 "$rc"
check "1: the original is removed right after systemd-run returns" test ! -e "$f"

# check 3: while the unit runs, where its copy lives
for _ in $(seq 1 10); do [ -d "/run/credentials/$unit.service" ] && break; sleep 0.2; done
fs=$(findmnt -n -o FSTYPE --target "/run/credentials/$unit.service" 2>/dev/null)
opts=$(findmnt -n -o OPTIONS --target "/run/credentials/$unit.service" 2>/dev/null)
swaps=$(tail -n +2 /proc/swaps | wc -l)
if [ "$fs" = ramfs ]; then pass "3: the unit's copy is on ramfs, swap cannot page it out"
elif [ "$fs" = tmpfs ] && [[ ",$opts," == *,noswap,* ]]; then pass "3: the unit's copy is on tmpfs with noswap, swap cannot page it out"
elif [ "$swaps" -eq 0 ]; then pass "3: the unit's copy is on ${fs:--} ($opts), which swap could page out; no swap is active here"
else fail "3: the unit's copy is on ${fs:--} ($opts) and $swaps swap areas are active: swap can put it on disk"; fi
# The check looks at the unit's copy only. The staged original under /run/hs/credentials lives on the plain /run tmpfs (no noswap) for the
# moment between its write and the end of systemd-run: swap could page it out in that moment (ADR 0038 JR16).

# check 4: nothing shows the value while it runs
systemctl show "$unit" > "$WORK/show" 2>&1
check "4: systemctl show of the unit does not show the value" lacks_value "$WORK/show"
# systemd 257 prints LoadCredential=[unprintable] in systemctl show; the transient unit file (systemctl cat) names the path
systemctl cat "$unit" > "$WORK/cat" 2>&1
check_out "4: the unit file names the path of the credential" "LoadCredential=pw:$f" cat "$WORK/cat"
check "4: the unit file does not show the value" lacks_value "$WORK/cat"

if inactive "$unit"; then
  if [ -f "$out" ] && cmp -s "$out" "$WORK/expect"; then pass "1: the unit read the value after the original was removed"
  else fail "1: the unit did not read the value (exit status $(systemctl show -p ExecMainStatus --value "$unit"); 243 = CREDENTIALS)"; fi
  check "2: after the unit ended its copy is gone" test ! -e "/run/credentials/$unit.service"
else fail "1: the unit did not end within 15 s"; fi

# check 2: a start that fails leaves nothing
run_failing() {   # run_failing <what> <unit> <systemd-run arguments...>: a start that must fail; the starter removes the original whatever happens
  local what=$1 unit=$2 f rc; shift 2
  f=$(stage "fail-$unit")
  systemd-run --unit="$unit" --property=LoadCredential=pw:"$f" --property=Type=exec "$@" >"$WORK/fail-$unit.log" 2>&1; rc=$?
  rm -f "$f"
  check "2 ($what): the start fails" test "$rc" -ne 0
  check "2 ($what): no staged copy is left" test -z "$(find "$STAGE" -name "t.$id.*" -print -quit)"
}
busy=hs-cred-test-$id-busy; UNITS+=("$busy")
systemd-run --unit="$busy" --property=Type=exec -- /bin/sleep 30 >/dev/null 2>&1
run_failing "name taken" "$busy" -- /bin/true
check "2 (name taken): the running unit got no credential" test ! -e "/run/credentials/$busy.service/pw"
systemctl stop "$busy" >/dev/null 2>&1
# a program that exists, run as a user that does not: systemd itself fails the start (217/USER). systemd-run refuses a missing program
# before systemd sees it, and a missing WorkingDirectory= did not fail the start on systemd 257.
nostart=hs-cred-test-$id-nostart; UNITS+=("$nostart")
run_failing "start fails in systemd" "$nostart" --property=User="hs-no-user-$id" -- /bin/true
check "2 (start fails in systemd): the unit failed in systemd" check_state "$nostart" failed
check "2 (start fails in systemd): systemd keeps no copy for the failed unit" test ! -e "/run/credentials/$nostart.service"

# check 4: the journal of the units and the systemd-run arguments
journalctl --sync >/dev/null 2>&1
for u in "${UNITS[@]}"; do journalctl -u "$u" --no-pager >> "$WORK/journal" 2>&1; done
check "4: the journal of the test units does not show the value" lacks_value "$WORK/journal"
check "4: the systemd-run arguments do not show the value" lacks_value "$WORK/args"
! lacks_value "$WORK/expect" || fail "the test value file is empty (the searches above found nothing to find)"

finish

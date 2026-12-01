#!/usr/bin/env bash
# The order in which `hs unlock` starts the units: everything except Samba, then the instances (the domain controller is one), then it
# WAITS for the domain controller, and only then Samba. winbind started first made every user lookup (sudo too) wait for an RPC timeout.
# Incus and the instances start under the lock over all instances (ADR 0038 JR25): while another job holds an instance, unlock waits and
# then leaves Incus off. Fake systemctl and incus, a probe that succeeds on the third try. No root, no network. The cases in which the
# lock has to exclude somebody need the real flock (Linux).
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_LANG=en HS_PLAIN=1 HS_CALLER=test
BIN=$WORK/bin; mkdir -p "$BIN"; LOG=$WORK/order.log
# is-active answers for the units of $ACTIVE; everything else is logged. PROBE_LOCK=1: while a unit starts, ask for the lock of an instance
# as another command would (without the entries, so the descriptors this process inherited do not count).
cat > "$BIN/systemctl" <<'FAKE'
#!/usr/bin/env bash
if [ "$1" = is-active ]; then
  case " ${ACTIVE:-} " in *" ${*: -1} "*) exit 0 ;; esac
  exit 3
fi
# cat <unit>: the loaded unit, with the block of a switch-off; OLD_UNIT=<unit>: that one is of a build from before it
if [ "$1" = cat ]; then
  printf '[Unit]\nConditionPathExists=!/run/hs/storage-locked\n'
  [ "${OLD_UNIT:-}" = "$2" ] || printf 'ConditionPathExists=!/run/hs/incus-off\n'
  exit 0
fi
echo "systemctl $*" >> "$LOG"
case "$1" in start|stop|reset-failed) echo "$* :: $([ -e "$HS_RUN_DIR/incus-off" ] && echo blocked || echo free)" >> "$WORK/block" ;; esac
# MARKER_UNWRITABLE=1: from the start of Incus on, nobody can write the block (a folder is in its place)
if [ "${MARKER_UNWRITABLE:-}" = 1 ] && [ "$*" = "start incus.service incus-startup.service" ]; then mkdir -p "$HS_RUN_DIR/incus-off"; fi
# what spin was told about Ctrl-C, as the call finds it
case "$1" in start|stop) echo "$* :: ${SPIN_INT_IGNORED:-unset}" >> "$WORK/spin.told" ;; esac
# GATE="<arguments>": this call does not end until $WORK/gate.go is there (a start that takes long)
if [ "${GATE:-}" = "$*" ]; then
  : > "$WORK/gate.at"
  for _ in {1..300}; do [ ! -e "$WORK/gate.go" ] || break; sleep 0.1; done
  : > "$WORK/gate.passed"
fi
# FAIL_INCUS=1: the start of Incus fails
if [ "${FAIL_INCUS:-}" = 1 ] && [ "$*" = "start incus.service incus-startup.service" ]; then echo "Job for incus.service failed."; exit 1; fi
# FAIL_STOP=<unit>: stopping that unit fails
if [ -n "${FAIL_STOP:-}" ] && [ "$*" = "stop $FAIL_STOP" ]; then echo "Job for $FAIL_STOP failed."; exit 1; fi
if [ "${PROBE_LOCK:-}" = 1 ] && { [ "$1" = start ] || [ "$1" = stop ]; }; then
  said=$(env -u HS_ILOCK_HELD bash -c '. "$1/lib/ilock.sh"; ilock --try web -- true; echo "$? $ilock_why"' probe.sh "$SCRIPTS")
  echo "${*:2} :: $said" >> "$WORK/during"
fi
FAKE
cat > "$BIN/incus" <<'FAKE'
#!/usr/bin/env bash
echo "incus $*" >> "$LOG"
case "$1" in
  info) [ "${NO_DC:-}" != 1 ] ;;
  list) echo '10.10.95.40 (enp5s0)' ;;
esac
FAKE
cat > "$BIN/probe" <<'FAKE'
#!/usr/bin/env bash
n=$(( $(cat "$WORK/probe.n" 2>/dev/null || echo 0) + 1 )); echo "$n" > "$WORK/probe.n"
echo "probe $1 try $n" >> "$LOG"
[ "$n" -ge "${PROBE_OK_AT:-3}" ]
FAKE
chmod +x "$BIN"/*
export PATH="$BIN:$PATH" LOG WORK SCRIPTS
export HS_RUN_DIR=$WORK/run; mkdir -p "$HS_RUN_DIR"
export HS_ILOCK_DIR=$WORK/lock
flock_standin
export HS_UNLOCK_UNITS=$WORK/units HS_INCUS=$BIN/incus HS_DC_PROBE=$BIN/probe HS_DC_SLEEP=0 HS_DC_WAIT=10 HS_TEST_START_UNITS=1
UNITS="zfs-mount.service incus.service samba-smbd.service samba-winbindd.service"
echo "$UNITS" > "$HS_UNLOCK_UNITS"
run() { : > "$LOG"; : > "$WORK/during"; : > "$WORK/block"; rm -f "$WORK/probe.n"; bash "$SCRIPTS/unlock.sh" >"$WORK/out" 2>&1; }
line() { grep -n "$1" "$LOG" | head -n1 | cut -d: -f1; }
INCUS_START='^systemctl start incus\.service incus-startup\.service$'
incus_starts() { grep -cE '^systemctl (start|restart) .*incus' "$LOG" || true; }

echo "-- the order"
run
check "the log has the steps" test -s "$LOG"
check_eq "one call starts Incus and its startup unit, and no other call starts anything of Incus" "1 1" "$(grep -c "$INCUS_START" "$LOG") $(incus_starts)"
check "Incus starts after the pool mounts" test "$(line 'start zfs-mount')" -lt "$(line "$INCUS_START")"
check "the instances start before the wait" test "$(line "$INCUS_START")" -lt "$(line 'probe')"
check "the wait ends before samba-smbd starts" test "$(grep -n 'try 3' "$LOG" | head -n1 | cut -d: -f1)" -lt "$(line 'start samba-smbd')"
check "samba-smbd and winbindd both start, after the wait" test "$(line 'start samba-winbindd')" -gt "$(line 'try 3')"
check "the probe was repeated until it answered" test "$(grep -c '^probe' "$LOG")" -eq 3
check "the probe got the address of the instance" grep -q 'probe 10.10.95.40' "$LOG"

echo "-- the domain controller never answers: Samba starts anyway"
export PROBE_OK_AT=99 HS_DC_WAIT=4
run
check "all four probes tried" test "$(grep -c '^probe' "$LOG")" -eq 4
check "samba still starts" grep -q 'start samba-winbindd' "$LOG"
unset PROBE_OK_AT; export HS_DC_WAIT=10

echo "-- no domain controller on this server: nothing to wait for"
NO_DC=1 run
check "no probe at all" test "$(grep -c '^probe' "$LOG")" -eq 0
check "samba starts" grep -q 'start samba-smbd' "$LOG"

echo "-- no domain (no winbindd unit): no wait"
echo "zfs-mount.service incus.service samba-smbd.service" > "$HS_UNLOCK_UNITS"
run
check "no probe" test "$(grep -c '^probe' "$LOG")" -eq 0
check "samba-smbd still starts last" test "$(line 'start samba-smbd')" -gt "$(line "$INCUS_START")"

echo "-- the other Incus units of the list are started by no call of their own"
echo "zfs-mount.service incus.socket incus.service incus-startup.service samba-smbd.service" > "$HS_UNLOCK_UNITS"
run
check_eq "still the one call" "1 1" "$(grep -c "$INCUS_START" "$LOG") $(incus_starts)"
echo "zfs-mount.service samba-smbd.service" > "$HS_UNLOCK_UNITS"
run
check_eq "a list without Incus: nothing of Incus is started" "0" "$(incus_starts)"

echo "-- Incus and the lock over all instances (ADR 0038 JR25)"
echo "zfs-mount.service incus.service samba-smbd.service samba-winbindd.service hs-disk-erc.service" > "$HS_UNLOCK_UNITS"
check "unlock waits up to 60 seconds" grep -qF 'HS_UNLOCK_WAIT:-60' "$SCRIPTS/unlock.sh"
ACTIVE=incus.service run
check_eq "only the daemon runs: the one call starts the rest" "1" "$(grep -c "$INCUS_START" "$LOG")"
ACTIVE="incus.service incus-startup.service" run
check_eq "both run: nothing of Incus is started" "0" "$(incus_starts)"
check_out "and unlock says so" 'Incus is running already' cat "$WORK/out"
check "winbind is started too, after the domain controller answered" test "$(line 'start samba-winbindd')" -gt "$(line 'try 3')"

# what parse_unlock of the web server answers for the output of the last run
web_reason() {
  python3 -c 'import importlib.util, sys
spec = importlib.util.spec_from_file_location("web_serve", sys.argv[1]); ws = importlib.util.module_from_spec(spec); spec.loader.exec_module(ws)
print(ws.parse_unlock(0, open(sys.argv[2], encoding="utf-8").read(), "a passphrase")[1])' "$SCRIPTS/web-serve.py" "$WORK/out" 2>&1
}

echo "-- the notice before the start"
run
check "unlock says before the start that Ctrl-C and a lost connection do not stop it now" \
  test "$(grep -n 'do not stop hs unlock' "$WORK/out" | head -n1 | cut -d: -f1)" -lt "$(grep -n 'Start Incus and the instances' "$WORK/out" | head -n1 | cut -d: -f1)"

echo "-- the start of Incus fails: the socket may listen, so nothing may ask Incus any more"
: > "$WORK/spin.told"
rc=0; FAIL_INCUS=1 run || rc=$?
# On a terminal spin traps Ctrl-C itself, over the ignore, unless it is told not to (checked below). The real signals further down go
# to runs that write into a pipe, where spin never traps, so they cannot see this
check_eq "the start and both stops tell spin to leave Ctrl-C ignored" "start 1,stop 1,stop 1" \
  "$(grep 'incus' "$WORK/spin.told" | sed 's/ .* :: / /' | paste -sd, -)"
check_eq "and no other start does" "0" "$(grep -v 'incus' "$WORK/spin.told" | grep -vc ':: unset$' || true)"
check_eq "unlock ends with 0, as before" "0" "$rc"
check_eq "the start was tried once" "1" "$(grep -c "$INCUS_START" "$LOG")"
check_eq "no call of incus" "0" "$(grep -c '^incus ' "$LOG" || true)"
check_eq "no wait for the domain controller" "0" "$(grep -c '^probe' "$LOG" || true)"
check_eq "winbind is not started" "0" "$(grep -c 'start samba-winbindd' "$LOG" || true)"
check "samba-smbd is" grep -q 'start samba-smbd' "$LOG"
# the calls that stop, one word each: the arguments of every systemctl stop, in order (a call with two units would show both in one entry)
stops() { grep -E '^systemctl (stop|disable|mask|kill) ' "$LOG" | sed 's/^systemctl //' | paste -sd, - || true; }
check_eq "Incus is switched off: the service alone, then the socket, and nothing else" "stop incus.service,stop incus.socket" "$(stops)"
check "after the start" test "$(line "$INCUS_START")" -lt "$(line '^systemctl stop incus\.service$')"
check "then the failed states are cleared, the service's too" \
  test "$(line '^systemctl stop incus\.socket$')" -lt "$(grep -n '^systemctl reset-failed incus\.service incus\.socket incus-startup\.service$' "$LOG" | tail -n1 | cut -d: -f1)"
check "before anything else is started" test "$(line '^systemctl stop incus\.socket$')" -lt "$(line 'start samba-smbd')"
check_out "a line says that the start failed and Incus is off" '^  ! The start of Incus failed\. Incus is switched off\.$' cat "$WORK/out"
check_out "that started apps keep running" 'Apps that had already started keep running' cat "$WORK/out"
check_out "that a shutdown does not stop them cleanly now, so hs unlock again first" \
  'server down does not stop them cleanly.*hs unlock again before a shutdown' cat "$WORK/out"
check_out "that nothing can start it until an unlock, an update or rebuild, or a reboot" \
  'systemd skips every start of Incus until .*hs unlock.*update, rebuild or system rollback.*reboot' cat "$WORK/out"
check_eq "and not that a request can wake it" "0" "$(grep -ci 'woken\|wake' "$WORK/out" || true)"
check_out "and to run hs unlock again" 'Next: hs unlock' cat "$WORK/out"
check_out "and why winbind waits" 'samba-winbindd is not started.*hs unlock' cat "$WORK/out"
check_eq "it does not say that instances are starting" "0" "$(grep -c 'Instances with start at boot' "$WORK/out" || true)"
check_match "the web says that Incus is off until hs unlock runs again" \
  'start of Incus failed.*Incus is off until .hs unlock. runs again.*keep running.*not stopped cleanly.*before one' "$(web_reason)"

echo "-- a stop fails: Incus may still start, and unlock says so"
rc=0; FAIL_INCUS=1 FAIL_STOP=incus.service run || rc=$?
check_eq "unlock ends with 0" "0" "$rc"
check_eq "the socket is not stopped: that would run incusd shutdown while the service may run" "stop incus.service" "$(stops)"
check_out "it says that Incus may still start" '^  ! The start of Incus failed\. Switching Incus off failed too: it may still start\.$' cat "$WORK/out"
check_eq "and not that it is off" "0" "$(grep -c 'Incus is switched off' "$WORK/out" || true)"
check_eq "no call of incus" "0" "$(grep -c '^incus ' "$LOG" || true)"
check_match "the web says it" 'may still start.*hs unlock' "$(web_reason)"
rc=0; FAIL_INCUS=1 FAIL_STOP=incus.socket run || rc=$?
check_eq "the socket's stop fails: unlock ends with 0" "0" "$rc"
check_out "and says that Incus may still start" 'it may still start\.$' cat "$WORK/out"
run
check_eq "a start that works stops nothing" "" "$(stops)"

echo "-- the block: a queued request must not wake Incus between the two stops (it would start the instances, and the socket's stop end them)"
marker=$HS_RUN_DIR/incus-off
at() { grep -F "$1 :: " "$WORK/block" | tail -n1 | sed 's/.* :: //'; }   # the block as it was at the last such call
cleared='reset-failed incus.service incus.socket incus-startup.service'
rm -rf "$marker"
FAIL_INCUS=1 run
check_eq "it is there before the first stop and at the second" "blocked blocked" "$(at 'stop incus.service') $(at 'stop incus.socket')"
check "and stays after the run" test -f "$marker"
check "it is not the marker of the locked storage" test ! -e "$HS_RUN_DIR/storage-locked"
run
check_eq "the next unlock takes it away before it clears the failed states and starts" "free free" \
  "$(at "$cleared") $(at 'start incus.service incus-startup.service')"
check_eq "the failed states are cleared once, right before the start" "1" "$(grep -cF "$cleared :: " "$WORK/block")"
check "and it is gone" test ! -e "$marker"
FAIL_INCUS=1 FAIL_STOP=incus.service run
check "a stop fails: the block stays" test -f "$marker"
ACTIVE="incus.service incus-startup.service" run
check "Incus runs: a left-over block is taken away, so a restart of Incus is not skipped" test ! -e "$marker"
FAIL_INCUS=1 MARKER_UNWRITABLE=1 run
check_eq "the block cannot be written: nothing is stopped" "" "$(stops)"
check_out "unlock says that Incus may still start" '^  ! The start of Incus failed\. Switching Incus off failed too: it may still start\.$' cat "$WORK/out"
check_out "and why" 'The block .*incus-off could not be written, so nothing was stopped' cat "$WORK/out"
check_eq "and not that it is off" "0" "$(grep -c 'Incus is switched off' "$WORK/out" || true)"
rmdir "$marker"
for unit in incus.service incus.socket incus-startup.service; do
  FAIL_INCUS=1 OLD_UNIT=$unit run
  check_eq "$unit is of an older build, without the block: nothing is stopped" "" "$(stops)"
  check_out "Incus may still start" 'it may still start\.$' cat "$WORK/out"
  check_out "the reason and the way out" 'do not know the block yet.*so nothing was stopped.*hs rebuild' cat "$WORK/out"
  check_eq "and nothing claims that it is off or blocked" "0" "$(grep -c 'switched off\|systemd skips every start' "$WORK/out" || true)"
  check "no block is left" test ! -e "$marker"
done
module=$ROOT/capabilities/incus/module.nix
check "the Incus module gives both conditions" \
  grep -qF 'ConditionPathExists = [ whenUnlocked.ConditionPathExists "!/run/hs/incus-off" ];' "$module"
check "and nix-matrix evaluates it" grep -qF 'systemd.sockets.incus.unitConfig.ConditionPathExists' "$ROOT/scripts/dev/nix-matrix.sh"

echo "-- spin with an ignored Ctrl-C (SPIN_INT_IGNORED, ui.sh live_spin): it leaves that alone, and installs its trap for everybody else"
spun() {   # spun <environment...>: the traps for INT after a live_spin in a shell that ignores INT
  # INT at its default when the shell starts, whatever the runner's is (CI runs the tests with it ignored): bash can neither trap nor
  # reset a signal that was ignored on entry, so both checks would only see what the runner left
  env --default-signal=INT "$@" bash -c '. "$1/lib/ui.sh"; trap "" INT; live_spin title "$2" true >/dev/null; trap -p INT' spun.sh "$SCRIPTS" "$WORK/spin.log"
}
check_match "with it INT stays ignored" "trap -- '' (SIG)?INT" "$(spun SPIN_INT_IGNORED=1)"
check_eq "without it, as before: its own trap, taken away at the end" "" "$(spun SPIN_INT_IGNORED=)"

if real_flock; then
  PROBE_LOCK=1 run
  check_out "during the start another command is refused an instance, and unlock is named" \
    '^incus\.service incus-startup\.service :: 75 all instances are being changed by hs unlock;' cat "$WORK/during"
  check_out "when Samba starts the lock is free again" '^samba-smbd\.service :: 0' cat "$WORK/during"
  check "nobody holds an instance lock afterwards" instances_free

  hold_recipe web
  rc=0; HS_UNLOCK_WAIT=2 run || rc=$?
  check_eq "a recipe holds an instance: unlock ends with 0" "0" "$rc"
  check_eq "a recipe holds: nothing of Incus is started" "0" "$(incus_starts)"
  check_out "a recipe holds: a line names the install" \
    "^  ! Incus and the instances were not started: $HOLDER_BUSY\$" cat "$WORK/out"
  release_instance

  hold_instance
  : > "$HS_RUN_DIR/incus-off"   # left by a failed start
  t0=$SECONDS; rc=0
  HS_UNLOCK_WAIT=2 run || rc=$?
  check "the block is taken away only under the lock: it stays while the instance is held" test -f "$HS_RUN_DIR/incus-off"
  took=$((SECONDS - t0))
  check_eq "an instance is held: unlock still ends with 0" "0" "$rc"
  check "after it waited" test "$took" -ge 2
  check_eq "nothing of Incus is started" "0" "$(incus_starts)"
  check_out "a line names the holder and its job" \
    "^  ! Incus and the instances were not started: 'web' is being changed by manage-ct\.sh \(job hs-job-ct-web-101010\); try again when it is done\.\$" cat "$WORK/out"
  check_out "and the next step" 'Next: hs unlock' cat "$WORK/out"
  check "the other units start" grep -q 'start hs-disk-erc' "$LOG"
  check "samba-smbd starts" grep -q 'start samba-smbd' "$LOG"
  check_eq "samba-winbindd stays stopped" "0" "$(grep -c 'start samba-winbindd' "$LOG")"
  check_out "and unlock says so" 'samba-winbindd is not started.*hs unlock' cat "$WORK/out"
  check_eq "no wait for the domain controller" "0" "$(grep -c '^probe' "$LOG")"
  check_match "the web reads that output and names the job" 'not started.*job hs-job-ct-web-101010' "$(web_reason)"

  echo "zfs-mount.service incus.service samba-smbd.service" > "$HS_UNLOCK_UNITS"
  HS_UNLOCK_WAIT=0 run
  check_eq "without a domain nothing is said about winbind" "0" "$(grep -c winbind "$WORK/out" || true)"
  echo "$UNITS" > "$HS_UNLOCK_UNITS"

  t0=$SECONDS
  ACTIVE="incus.service incus-startup.service" HS_UNLOCK_WAIT=20 run
  check "Incus runs already: no wait for the held instance" test $((SECONDS - t0)) -lt 15
  check_eq "and nothing of Incus is started" "0" "$(incus_starts)"
  check_out "it says that Incus runs" 'Incus is running already' cat "$WORK/out"

  echo "-- the whole command: the last line and the push message"
  export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_STATE_DB=$WORK/ev.db HS_EVENT_NOROOT=1 HS_NOTIFY_URL=http://push.test/topic
  mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR"
  # an encrypted pool, and no LUKS disk of this machine
  cat > "$BIN/zfs" <<'FAKE'
#!/usr/bin/env bash
case "$1" in
  list)   # as zfs does: an open encrypted root stays listed; without encryption the root and the key state are "-"
    if [ -n "${ZFS_NONE:-}" ]; then :
    elif [ -n "${ZFS_PLAIN:-}" ]; then printf 'tank\t-\t-\ntank/data\t-\t-\n'
    elif [ -e "$WORK/zfs-open" ]; then printf 'tank\ttank\tavailable\ntank/data\ttank\tavailable\n'
    else printf 'tank\ttank\tunavailable\ntank/data\ttank\tunavailable\n'; fi ;;
  load-key) echo "zfs load-key" >> "$LOG"; cat >/dev/null; : > "$WORK/zfs-open" ;;
esac
FAKE
  cat > "$BIN/curl" <<'FAKE'
#!/usr/bin/env bash
a="$*"; echo "curl ${a//$'\n'/ }" >> "$WORK/curl.calls"
FAKE
  printf '#!/usr/bin/env bash\n' > "$BIN/lsblk"
  chmod +x "$BIN/zfs" "$BIN/curl" "$BIN/lsblk"
  whole() {
    rm -f "$WORK/zfs-open" "$WORK/curl.calls" "$WORK/probe.n"; : > "$LOG"
    env -u HS_TEST_START_UNITS HS_DISK_PASSPHRASE=secret bash "$SCRIPTS/unlock.sh" >"$WORK/out" 2>&1
  }
  rc=0; HS_UNLOCK_WAIT=0 whole || rc=$?
  check_eq "hs unlock with a held instance ends with 0" "0" "$rc"
  check "the disks are open" test -e "$WORK/zfs-open"
  check_out "the last line says that Incus is off" 'Unlocked.*Incus and the instances are not started' cat "$WORK/out"
  check_out "the push message names the job" 'not started:.*job hs-job-ct-web-101010' cat "$WORK/curl.calls"
  check_out "at the normal priority" 'Priority: default' cat "$WORK/curl.calls"
  release_instance

  rc=0; whole || rc=$?
  check_eq "the next hs unlock, with the job done, ends with 0" "0" "$rc"
  check_eq "it starts Incus" "1" "$(grep -c "$INCUS_START" "$LOG")"
  check "and winbind after the domain controller answered" test "$(line 'start samba-winbindd')" -gt "$(line 'try 3')"
  check_out "the push message as before" 'services are starting' cat "$WORK/curl.calls"
  check_out "at the low priority" 'Priority: low' cat "$WORK/curl.calls"

  rc=0; FAIL_INCUS=1 whole || rc=$?
  check_eq "a failed start: hs unlock ends with 0" "0" "$rc"
  check_out "the last line says that Incus did not start" 'Unlocked.*The start of Incus failed' cat "$WORK/out"
  check_out "so does the push message" 'start of Incus failed.*hs unlock' cat "$WORK/curl.calls"
  check_out "at the normal priority" 'Priority: default' cat "$WORK/curl.calls"
  check_eq "and still no call of incus" "0" "$(grep -c '^incus ' "$LOG" || true)"
  check_out "the push message names what to do before a shutdown" 'switched off.*keep running.*shutdown.*hs unlock' cat "$WORK/curl.calls"

  echo "-- a second hs unlock on a server with encrypted ZFS only: the pool stays open, no passphrase is there to give"
  second() {   # no LUKS disk, the pool as the run before left it; no passphrase in the environment, nothing on standard input
    rm -f "$WORK/curl.calls" "$WORK/probe.n"; : > "$LOG"
    env -u HS_TEST_START_UNITS -u HS_DISK_PASSPHRASE bash "$SCRIPTS/unlock.sh" >"$WORK/out" 2>&1 </dev/null
  }
  check "the pool is still open after the failed start" test -e "$WORK/zfs-open"
  rc=0; second || rc=$?
  check_eq "after a failed start: ends with 0" "0" "$rc"
  check_eq "and starts Incus" "1" "$(grep -c "$INCUS_START" "$LOG")"
  check_eq "without opening anything" "0" "$(grep -c 'load-key' "$LOG" || true)"
  check_eq "and without asking a passphrase" "0" "$(grep -ci 'passphrase' "$WORK/out" || true)"
  check "and winbind after the domain controller" test "$(line 'start samba-winbindd')" -gt "$(line 'try 3')"
  hold_instance
  rc=0; HS_UNLOCK_WAIT=0 whole || rc=$?
  release_instance
  rc=0; second || rc=$?
  check_eq "after a skip: the second run starts Incus too" "0 1" "$rc $(grep -c "$INCUS_START" "$LOG")"
  rc=0; ACTIVE="incus.service incus-startup.service" second || rc=$?
  check_eq "with Incus running, as before: ends with 0 and starts nothing" "0 0" "$rc $(grep -c '^systemctl ' "$LOG" || true)"
  check_out "and says that there is nothing to unlock" 'No encrypted disk or pool found' cat "$WORK/out"
  echo "zfs-mount.service samba-smbd.service" > "$HS_UNLOCK_UNITS"
  rc=0; second || rc=$?
  check_eq "a server whose list has no Incus: as before" "0 0" "$rc $(grep -c '^systemctl ' "$LOG" || true)"
  echo "$UNITS" > "$HS_UNLOCK_UNITS"
  for kind in ZFS_PLAIN ZFS_NONE; do   # no encryption at all (ZFS without it, or no pool): as before, also with Incus down
    rc=0; export "$kind=1"; second || rc=$?; unset "$kind"
    check_eq "no encryption ($kind), Incus down: ends with 0 and starts nothing" "0 0" "$rc $(grep -c '^systemctl ' "$LOG" || true)"
    check_out "with the same message" 'No encrypted disk or pool found' cat "$WORK/out"
    check_eq "and nothing about Incus" "0" "$(grep -c 'Incus' "$WORK/out" || true)"
  done
  echo "-- a second hs unlock with a vault that is not open (its device is missing): refused"
  echo 0000-vault > "$HS_STATE_DIR/vault-uuid"
  rc=0; HS_VAULT_DIR=$WORK/vault second || rc=$?
  check_eq "it ends with an error and starts nothing" "1 0" "$rc $(grep -c '^systemctl ' "$LOG" || true)"
  check_out "it says that the vault is closed" 'vault is closed' cat "$WORK/out"
  rc=0; HS_VAULT_OPEN=1 second || rc=$?
  check_eq "with the vault open it goes on" "0 1" "$rc $(grep -c "$INCUS_START" "$LOG")"
  rm -f "$HS_STATE_DIR/vault-uuid"
  echo "-- a boot with a recorded LUKS disk unplugged and no vault: the storage is marked locked, so not everything is open"
  echo 0000-luks > "$HS_STATE_DIR/luks-uuids"; rm -f "$HS_RUN_DIR/storage-locked"
  : > "$WORK/zfs-open"
  : > "$HS_RUN_DIR/storage-locked"   # as the boot step leaves it
  rc=0; second || rc=$?
  check_eq "as on develop: ends with 0 and starts nothing" "0 0" "$rc $(grep -c '^systemctl ' "$LOG" || true)"
  check_out "with the same message" 'No encrypted disk or pool found' cat "$WORK/out"
  check "and the marker of the locked storage stays" test -e "$HS_RUN_DIR/storage-locked"
  rm -f "$HS_STATE_DIR/luks-uuids" "$HS_RUN_DIR/storage-locked"

  echo "-- real signals to the process group, as a terminal sends them"
  # signals.py <how>: hs unlock in a process group of its own, its output into a pipe. It waits until a call is at the gate.
  # start: during the start of Incus Ctrl-C, then the connection drops (HUP, and the pipe is closed); is the lock still held?
  # int|hup: one signal at the gate. wait: Ctrl-C while unlock waits for the lock.
  cat > "$WORK/signals.py" <<'PY'
import os, signal, subprocess, sys, time
how, scripts, work = sys.argv[1], os.environ["SCRIPTS"], os.environ["WORK"]
def default():
    for s in (signal.SIGINT, signal.SIGHUP, signal.SIGPIPE):
        signal.signal(s, signal.SIG_DFL)
def there(test):
    for _ in range(300):
        if test():
            return True
        time.sleep(0.1)
    return False
def lock():   # the status another command gets when it asks for an instance now
    env = {k: v for k, v in os.environ.items() if k != "HS_ILOCK_HELD"}
    return subprocess.run(["bash", "-c", '. "$1/lib/ilock.sh"; ilock --try web -- true', "p", scripts], env=env,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode
p = subprocess.Popen(["bash", scripts + "/unlock.sh"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                     start_new_session=True, preexec_fn=default)
result = []
if how == "wait":
    there(lambda: "start zfs-mount" in open(os.environ["LOG"]).read())
    time.sleep(2)
    os.killpg(p.pid, signal.SIGINT)
elif not there(lambda: os.path.exists(work + "/gate.at")):
    result.append("never at the gate")
elif how == "start":
    for s in (signal.SIGINT, signal.SIGHUP, signal.SIGINT):
        os.killpg(p.pid, s)
        time.sleep(0.5)
    p.stdout.close()
    time.sleep(0.5)
    result.append("running=%s lock=%s ended-early=%s" % (p.poll() is None, lock(), os.path.exists(work + "/gate.passed")))
    open(work + "/gate.go", "w").close()
else:
    os.killpg(p.pid, signal.SIGINT if how == "int" else signal.SIGHUP)
try:
    result.append("exit=%s" % p.wait(timeout=20))
except subprocess.TimeoutExpired:
    os.killpg(p.pid, signal.SIGKILL)
    result.append("still running")
result.append("lock-after=%s" % lock())
print(" ".join(result))
PY
  signals() {   # signals <how> [environment...]
    local how=$1; shift
    rm -f "$WORK/zfs-open" "$WORK/curl.calls" "$WORK/probe.n" "$WORK/gate.at" "$WORK/gate.go" "$WORK/gate.passed"; : > "$LOG"
    env -u HS_TEST_START_UNITS HS_DISK_PASSPHRASE=secret "$@" timeout 90 python3 "$WORK/signals.py" "$how" 2>&1
  }
  out=$(signals start "GATE=start incus.service incus-startup.service")
  check_eq "Ctrl-C, a hangup and a closed terminal during the start: unlock keeps the lock until the start ends, then ends with 0" \
    "running=True lock=75 ended-early=False exit=0 lock-after=0" "$out"
  check "the start was not ended by the signals" test -e "$WORK/gate.passed"
  check "winbind is started after it, with the terminal gone" grep -q 'start samba-winbindd' "$LOG"
  check "and the push message is sent" grep -q 'services are starting' "$WORK/curl.calls"

  check_eq "the same while Incus is switched off after a failed start: the lock is held during the stops" \
    "running=True lock=75 ended-early=False exit=0 lock-after=0" "$(signals start FAIL_INCUS=1 'GATE=stop incus.service')"
  check "and both stops happen" grep -q '^systemctl stop incus\.socket$' "$LOG"
  : > "$WORK/during"; PROBE_LOCK=1 FAIL_INCUS=1 run
  check_eq "at both stops another command is refused an instance" "2" "$(grep -cE '^incus\.(service|socket) :: 75 ' "$WORK/during")"

  check_eq "after the start Ctrl-C ends unlock as before" "exit=-2 lock-after=0" "$(signals int 'GATE=start samba-smbd.service')"
  check_eq "and so does a hangup" "exit=-1 lock-after=0" "$(signals hup 'GATE=start samba-smbd.service')"
  check_eq "before the start too: here at the pool mounts" "exit=-2 lock-after=0" "$(signals int 'GATE=start zfs-mount.service')"
  hold_instance
  check_eq "and while unlock waits for the lock Ctrl-C ends it (the holder keeps the lock)" "exit=-2 lock-after=75" "$(signals wait HS_UNLOCK_WAIT=40)"
  check_eq "without having started Incus" "0" "$(incus_starts)"
  release_instance
  rm -f "$BIN/zfs" "$BIN/curl" "$BIN/lsblk"

  echo "-- the job ends during the wait: Incus starts"
  hold_instance
  ( sleep 2; rm -f "$WORK/holder.keep" ) &
  releaser=$!
  HS_UNLOCK_WAIT=30 run
  wait "$releaser"; release_instance
  check_eq "the start follows the wait" "1" "$(grep -c "$INCUS_START" "$LOG")"
  check_eq "and nothing is reported as left out" "0" "$(grep -c 'not started' "$WORK/out" || true)"
else
  skip "the cases in which the lock excludes somebody need the real flock"
fi

echo "-- a closed vault: the Incus socket and the autostart wait with incus.service (else the socket hits its trigger limit)"
mod=$(dirname "$0")/../capabilities/incus/module.nix
check "incus.service waits for the unlock" grep -q 'systemd.services.incus.unitConfig = incusMayStart' "$mod"
check "incus.socket waits too" grep -q 'systemd.sockets.incus.unitConfig = incusMayStart' "$mod"
check "incus-startup waits too" grep -q 'systemd.services.incus-startup.unitConfig = incusMayStart' "$mod"
finish

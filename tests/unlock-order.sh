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
echo "systemctl $*" >> "$LOG"
if [ "${PROBE_LOCK:-}" = 1 ] && [ "$1" = start ]; then
  said=$(env -u HS_ILOCK_HELD bash -c '. "$1/lib/ilock.sh"; ilock --try web -- true; echo "$? $ilock_why"' probe.sh "$SCRIPTS")
  echo "${*:2} :: $said" >> "$WORK/during"
fi
FAKE
cat > "$BIN/incus" <<'FAKE'
#!/usr/bin/env bash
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
export HS_ILOCK_DIR=$WORK/lock
flock_standin
export HS_UNLOCK_UNITS=$WORK/units HS_INCUS=$BIN/incus HS_DC_PROBE=$BIN/probe HS_DC_SLEEP=0 HS_DC_WAIT=10 HS_TEST_START_UNITS=1
UNITS="zfs-mount.service incus.service samba-smbd.service samba-winbindd.service"
echo "$UNITS" > "$HS_UNLOCK_UNITS"
run() { : > "$LOG"; : > "$WORK/during"; rm -f "$WORK/probe.n"; bash "$SCRIPTS/unlock.sh" >"$WORK/out" 2>&1; }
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

if real_flock; then
  PROBE_LOCK=1 run
  check_out "during the start another command is refused an instance, and unlock is named" \
    '^incus\.service incus-startup\.service :: 75 all instances are being changed by hs unlock;' cat "$WORK/during"
  check_out "when Samba starts the lock is free again" '^samba-smbd\.service :: 0' cat "$WORK/during"
  check "nobody holds an instance lock afterwards" instances_free

  hold_instance
  t0=$SECONDS; rc=0
  HS_UNLOCK_WAIT=2 run || rc=$?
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
  reason=$(python3 -c 'import importlib.util, sys
spec = importlib.util.spec_from_file_location("web_serve", sys.argv[1]); ws = importlib.util.module_from_spec(spec); spec.loader.exec_module(ws)
print(ws.parse_unlock(0, open(sys.argv[2], encoding="utf-8").read(), "a passphrase")[1])' "$SCRIPTS/web-serve.py" "$WORK/out" 2>&1)
  check_match "the web reads that output and names the job" 'not started.*job hs-job-ct-web-101010' "$reason"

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
  list) [ -e "$WORK/zfs-open" ] || printf 'tank\ttank\tunavailable\n' ;;
  load-key) cat >/dev/null; : > "$WORK/zfs-open" ;;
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
check "incus.service waits for the unlock" grep -q 'systemd.services.incus.unitConfig = whenUnlocked' "$mod"
check "incus.socket waits too" grep -q 'systemd.sockets.incus.unitConfig = whenUnlocked' "$mod"
check "incus-startup waits too" grep -q 'systemd.services.incus-startup.unitConfig = whenUnlocked' "$mod"
finish

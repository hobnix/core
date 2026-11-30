#!/usr/bin/env bash
# No unit that a switch starts or waits for may wait for an instance lock: update, rebuild and system rollback hold the lock over all
# instances while they switch (scripts/dev/switch_units.py). No root, no nix.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
SCAN="python3 $SCRIPTS/dev/switch_units.py"
T=$WORK/switch
mkdir -p "$T/scripts"

check "no unit that a switch starts in this repository waits for an instance lock" $SCAN "$ROOT"
names=$($SCAN --names "$ROOT" | tr -d '\r')
for unit in bulk-mount hs-ext-boot hs-job-reconcile hs-setup-code hs-unlock; do
  check "the scan reads $unit" grep -qx "$unit" <<<"$names"
done
check "a service only a timer starts is not one of them" bash -c "! grep -qx hs-backup <<<'$names'"

# A running automatic app update (#1339) is left alone by a switch: restartIfChanged = false is what makes switch-to-configuration skip a
# changed unit (neither stopped nor started, whatever stopIfChanged says), and no target wants it, so a switch does not start it either.
check "the automatic app update is not a unit a switch starts" bash -c "! grep -qx hs-apps-autoupdate <<<'$names'"
# its locked steps run in sessions of their own: a stop of the service still reaches them only through the cgroup, systemd's default
check "a stop of it signals its whole cgroup (no KillMode set)" python3 -c '
import sys
sys.path.insert(0, sys.argv[1] + "/dev")
from switch_units import services
texts = [text for name, _, text in services(sys.argv[2])[0] if name == "hs-apps-autoupdate"]
sys.exit(not (len(texts) == 1 and "KillMode" not in texts[0]))
' "$SCRIPTS" "$ROOT"
left_alone() {   # left_alone <unit>: a switch neither stops nor restarts it while it runs
  python3 -c '
import re, sys
sys.path.insert(0, sys.argv[1] + "/dev")
from switch_units import services
texts = [text for name, _, text in services(sys.argv[2])[0] if name == sys.argv[3]]
sys.exit(not (len(texts) == 1 and re.search(r"(?m)^\s*restartIfChanged\s*=\s*false;", texts[0]) and "reloadIfChanged" not in texts[0]))
' "$SCRIPTS" "$ROOT" "$1"
}
check "and a switch neither stops nor restarts it while it runs" left_alone hs-apps-autoupdate
# The same for two timer jobs that can wait for an instance lock (the container drill up to 30 minutes, the health check 10 s for each
# busy instance when it pauses apps): a restarted one would hold up the switch that holds that lock.
for unit in hs-backup-drill-ct hs-health-check; do
  check "$unit is not a unit a switch starts" bash -c "! grep -qx $unit <<<'$names'"
  check "a switch neither stops nor restarts a running $unit" left_alone "$unit"
done

with() {   # with <lines...>: a repository of one module
  printf '%s\n' '{' "$@" '}' > "$T/module.nix"
}
unit() {   # unit <script line> [<more lines>...]: a service a switch starts that runs scripts/a.sh with this line in it
  printf '%s\n' "$1" > "$T/scripts/a.sh"; shift
  with '  systemd.services.hs-a = {' '    wantedBy = [ "multi-user.target" ];' "$@" '    script = "bash ${./scripts}/a.sh";' '  };'
}
unit 'ilock_hold --try web'
check "a take that does not wait passes" $SCAN "$T"
unit 'ilock_hold_for_switch; ilock --wait 0 web -- true'
check "and so does a wait of 0 seconds" $SCAN "$T"
unit 'ilock_all --wait 60 -- true'
check_out "a script of the unit with --wait fails" 'a\.sh:1: hs-a, which a switch starts' $SCAN "$T"
unit 'bash "$here/lib/ilock.sh" run --wait 5 web -- true'
check_out "also as a program" 'may not wait for an instance lock' $SCAN "$T"
unit 'HS_CALLER=timer bash x.sh'
check_out "a script that makes itself a timer fails" 'may not wait for an instance lock' $SCAN "$T"
unit '# ilock_all --wait 60 -- true'
check "a comment does not count" $SCAN "$T"
unit 'true' '    environment.HS_CALLER = "timer";'
check_out "a unit with the caller timer fails" 'a switch starts hs-a, and it runs as a timer' $SCAN "$T"
printf '%s\n' 'ilock_all --wait 60 -- true' > "$T/scripts/a.sh"
with '  systemd.services.hs-a = {' '    environment.HS_CALLER = "timer";' '    startAt = "daily";' '    script = "bash ${./scripts}/a.sh";' '  };' \
  '  systemd.services.hs-b = {' '    wantedBy = [ "multi-user.target" ];' '  };'
check "a service that only a timer starts may wait" $SCAN "$T"
printf '%s\n' '{ wantedBy = [ "multi-user.target" ]; environment.HS_CALLER = "timer"; }' > "$T/other.nix"
with '  systemd.services.hs-c = lib.mkIf on (import ./other.nix { });'
check_out "a service from an imported file is read" 'a switch starts hs-c' $SCAN "$T"
rm "$T/other.nix"
with '  systemd.services = { hs-a = { }; };'
check_out "a form it cannot read fails" 'cannot read' $SCAN "$T"

# the stand-in for flock that tests/lib.sh gives a host without one (Git Bash)
S=$WORK/standin/flock
flock_standin_write "$S"
mkdir -p "$HS_ILOCK_DIR/instance"
standin_on() {   # standin_on <file> <flock arguments>: the stand-in with <file> open as descriptor 9
  local file=$1; shift
  "$S" "$@" 9>>"$file" 2>/dev/null
}
check "the stand-in grants the lock over all instances" standin_on "$HS_ILOCK_DIR/instance-all" -n -x 9
check "and the lock of one instance" standin_on "$HS_ILOCK_DIR/instance/web" -n -x 9
for a in "-n 9" "-w 5 9" "-n -x 9"; do
  # shellcheck disable=SC2086
  check "it does not grant a storage lock (flock $a)" bash -c '! "$0" "$@" 9>>"$HS_ILOCK_DIR/../bulk.lock" 2>/dev/null' "$S" $a
done
check "nor a lock around a command" bash -c '! "$1" -n -x "$HS_ILOCK_DIR/instance-all" true 2>/dev/null' _ "$S"
check_out "a test that asked it for another lock cannot pass" 'needs the real flock'   bash -c '. "$1/tests/lib.sh"; mkdir -p "$WORK/noflock"; flock_standin_write "$WORK/noflock/flock"; "$WORK/noflock/flock" -n 9 9>>"$WORK/other" 2>/dev/null; ! finish' _ "$ROOT"

finish

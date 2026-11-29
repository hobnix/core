#!/usr/bin/env bash
# Every service a timer of the .nix files starts has HS_CALLER=timer (scripts/dev/timer_units.py; the evaluated configuration is
# checked by scripts/dev/nix-matrix.sh). No root, no nix.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
SCAN="python3 $SCRIPTS/dev/timer_units.py"
T=$WORK/timers
mkdir -p "$T"

check "every timer of this repository starts a service with HS_CALLER=timer" $SCAN "$ROOT"
check_match "the scan reads startAt and systemd.timers" '^hs-backup .*hs-event-notify ' "$($SCAN --names "$ROOT" | grep -xE 'hs-backup|hs-event-notify' | tr '\n' ' ')"

with() {   # with <lines...>: a repository of one module
  printf '%s\n' '{' "$@" '}' > "$T/module.nix"
}
with '  systemd.services.hs-a = {' '    description = "a";' '    environment.HS_CALLER = "timer";' '    startAt = "daily";' '  };'
check "a startAt service with the caller passes" $SCAN "$T"
with '  systemd.services.hs-a = {' '    description = "a";' '    startAt = "daily";' '  };'
check_out "a startAt service without it fails" 'the timer hs-a starts' $SCAN "$T"
with '  systemd.services.hs-a = {' '    environment = {' '      HS_CALLER = "timer";' '    };' '  };' '  systemd.timers.hs-a = {' '  };'
check "an environment block counts" $SCAN "$T"
with '  systemd.services.hs-a = {' '    # environment.HS_CALLER = "timer";' '  };' '  systemd.timers.hs-a = {' '  };'
check_out "a comment does not count" 'the timer hs-a starts' $SCAN "$T"
with '  systemd.services.hs-a = {' '    environment.HS_CALLER = "ui";' '  };' '  systemd.timers.hs-a = lib.mkIf on {' '  };'
check_out "another caller fails" 'the timer hs-a starts' $SCAN "$T"
with '  systemd.services.hs-b = {' '    environment.HS_CALLER = "timer";' '  };' '  systemd.services.hs-a = {' '    startAt = "daily";' '  };'
check_out "the caller of another service does not count" 'the timer hs-a starts' $SCAN "$T"
with '  systemd.timers = { hs-a = { }; };'
check_out "a form it cannot read fails" 'cannot read' $SCAN "$T"

finish

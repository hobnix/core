#!/usr/bin/env bash
# hs sys setup plan|start wizard-done: the Rust operation (rust:setup, hobnix_core::ops "setup wizard-done", an inline change of ADR 0046 C5)
# and `setup-change.sh` side by side on a first-run.json in a temporary folder. The contract of the rows is stdout and the exit code: both must
# be the same, byte for byte.
# Not compared: the lock of /run/hs/lock/first-run (a unit test of hobnix-core takes it; a hardware step races it with the web setup) and
# the text on stderr of a usage error.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, off Linux or without python3, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_JOB_ID
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_PYTHON=python3 HS_LOCK="$WORK/lock" HS_FIRST_RUN_FILE="$WORK/first-run.json"
mkdir -p "$WORK/lock"

answer() {   # answer <tool> <verb> <action>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then "$BASH" "$root/scripts/setup-change.sh" "$@" 2>/dev/null </dev/null; else "$bin" setup "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
# same <what> <words...>: both tools on the same file, then the file after each (the state is put back between them)
same() {
  local what=$1 start=$2; shift 2
  put "$start"; local a b fa fb
  a=$(answer bash "$@"); fa=$(cat "$HS_FIRST_RUN_FILE" 2>/dev/null || echo none)
  put "$start"
  b=$(answer rust "$@"); fb=$(cat "$HS_FIRST_RUN_FILE" 2>/dev/null || echo none)
  check_eq "$what: answer" "$a" "$b"
  check_eq "$what: wizard afterwards" "$(wizard_of "$fa")" "$(wizard_of "$fb")"
}
put() { rm -f "$HS_FIRST_RUN_FILE"; [ "$1" = none ] || printf '%s' "$1" >"$HS_FIRST_RUN_FILE"; }
wizard_of() { printf '%s' "$1" | python3 -c 'import json,sys
try:
    d = json.load(sys.stdin)
except ValueError:
    print("unreadable"); raise SystemExit
print(d.get("state"), d.get("wizard", "-"), d.get("user", "-"), d.get("done", "-"))'; }

open='{"state":"done","user":"adminuser","done":1,"wizard":"open"}'
for verb in plan start; do
  echo "-- $verb"
  same "$verb: an open wizard" "$open" "$verb" wizard-done
  same "$verb: a closed wizard" '{"state":"done","user":"adminuser","done":1,"wizard":"done"}' "$verb" wizard-done
  same "$verb: a record without the field" '{"state":"done","user":"adminuser","done":1}' "$verb" wizard-done
  same "$verb: a setup that waits for its code" '{"state":"pending","hash":"","issued":0,"expires":0,"fails":0}' "$verb" wizard-done
  same "$verb: no file" none "$verb" wizard-done
  same "$verb: a file that is not JSON" 'not json' "$verb" wizard-done
  same "$verb: an unknown action" "$open" "$verb" nonsense
  same "$verb: no action" "$open" "$verb"
done
echo "-- the rest of the record stays"
put "$open"; "$bin" setup start wizard-done >/dev/null
check_eq "user and time are kept" "done done adminuser 1" "$(wizard_of "$(cat "$HS_FIRST_RUN_FILE")")"
check_eq "the file is private" "600" "$(stat -c %a "$HS_FIRST_RUN_FILE")"
finish; exit $?

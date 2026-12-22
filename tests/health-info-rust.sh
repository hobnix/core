#!/usr/bin/env bash
# `hobnix health --info` (hobnix_core::health::info_lines) and `scripts/health-check.sh --info` side by side: the info rows of the health checks of
# the packages that are on (package, check id, title, message), which are no problems. The rows come from lib/pkg_slots.py, a fake in a copy of the
# scripts folder here. Contract: stdout byte for byte and the exit code (always 0), nothing written.
# Not compared: a python that is not on the PATH (the script looks for python3, the program for HS_PYTHON or python3 in the same PATH, the same).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77).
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_PYTHON
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_CALLER=test
cp -R "$SCRIPTS" "$WORK/scripts"
export HS_SCRIPTS=$WORK/scripts
DATA=$WORK/info
fake() {   # fake <exit code>: pkg_slots.py prints $DATA for `info`, and the arguments it got otherwise
  printf '#!/usr/bin/env python3\nimport sys\nif sys.argv[1:] == ["info"]:\n    sys.stdout.write(open("%s").read())\nelse:\n    sys.stdout.write("wrong arguments: %%s\\n" %% sys.argv[1:])\nsys.exit(%s)\n' "$DATA" "$1" > "$WORK/scripts/lib/pkg_slots.py"
}
compare() {   # compare <what>
  bash "$WORK/scripts/health-check.sh" --info </dev/null >"$WORK/sh.out" 2>/dev/null; echo $? > "$WORK/sh.rc"
  "$bin" health --info </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err"; echo $? > "$WORK/rs.rc"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 600) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 600) $(head -c 300 "$WORK/rs.err")"; fi
}
printf 'hx\tstale\tHx tool\tpc is off\nother\tping\tPing\tno answer\n' > "$DATA"
fake 0
compare "two rows"
: > "$DATA"
compare "no row"
printf 'a\tb\tc\td' > "$DATA"
compare "a last line without a newline"
printf 'hx\tstale\tHx tool\tpc is off\n' > "$DATA"
fake 3
compare "the program fails after printing: the exit code is still 0"
rm -f "$WORK/scripts/lib/pkg_slots.py"
compare "no pkg_slots.py"
check_eq "the exit code is 0" "0" "$(cat "$WORK/rs.rc")"
finish

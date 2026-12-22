#!/usr/bin/env bash
# The program-first start of scripts/notify.sh (ADR 0034): `hobnix notify send` sends when it is there, the script is the fallback. A fake
# `hobnix` (HOBNIX_BIN) answers with the exit code of each case, a fake curl counts what the script sends. The rule: the program's answer is
# final, except 126/127 (it did not run), 75 (it did nothing), 101 (panic) and above 128 (a signal): then the script sends, once.
# Not tested here: a channel folder that the caller cannot read (the script goes through sudo; the caller of this test is root or owns it).
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
mkdir -p "$WORK/bin" "$WORK/state"
printf '#!/usr/bin/env bash\na="$*"; echo "${a//$'"'"'\\n'"'"'/ }" >> "%s/curl.log"\nexit 0\n' "$WORK" > "$WORK/bin/curl"
printf '#!/usr/bin/env bash\nexit 0\n' > "$WORK/bin/logger"
chmod +x "$WORK/bin/curl" "$WORK/bin/logger"
export PATH=$WORK/bin:$PATH NTFY_HOST=Home HS_STATE_DIR=$WORK/state HS_HELD_DIR=$WORK/held HS_LANG=en HS_NOTIFY_NO_SUDO=1
export HS_NOTIFY_URL=https://one.test/t HS_NOTIFY_URL_SECOND='' HS_NOTIFY_SECOND_MIN=high HS_EVENT_NOROOT=1
unset HOBNIX_BIN
N="bash $SCRIPTS/notify.sh"

# a program that answers with this exit code, and writes the words it was given
fake() { printf '#!/usr/bin/env bash\necho "$*" >> "%s/asked.log"\n%s\n' "$WORK" "$1" > "$WORK/hobnix"; chmod +x "$WORK/hobnix"; export HOBNIX_BIN=$WORK/hobnix; }
sends() { [ -f "$WORK/curl.log" ] && wc -l < "$WORK/curl.log" | tr -d ' ' || echo 0; }
run() {   # run <what> <exit code of the notify.sh> <sends of the script>
  local what=$1 code=$2 n=$3
  rm -f "$WORK/curl.log" "$WORK/asked.log"
  local rc=0; $N --category problem "Title" "Text" high >/dev/null 2>&1 || rc=$?
  check_eq "$what: exit code" "$code" "$rc"
  check_eq "$what: sends of the script" "$n" "$(sends)"
}

echo "-- the program is not there"
unset HOBNIX_BIN
run "no program" 0 1
export HOBNIX_BIN=$WORK/nosuch
run "a program that is not a file" 0 1
printf 'not executable\n' > "$WORK/noexec"; export HOBNIX_BIN=$WORK/noexec
run "a program that cannot run" 0 1

echo "-- the program answers"
fake 'exit 0'
run "the program took it" 0 0
check_eq "the program got the words as they were" "notify send --category problem Title Text high" "$(cat "$WORK/asked.log")"
fake 'exit 1'
run "the program says no (strict)" 1 0
fake 'exit 3'
run "any other small code is final" 3 0
fake 'exit 74'
run "74 is final" 74 0

echo "-- the program did not do it: the script sends once"
for c in 75 101 126 127 129 139 255; do
  fake "exit $c"
  run "the program ended with $c" 0 1
done
fake 'kill -SEGV $$'
run "the program died by a signal" 0 1
fake 'exit 0'
echo "-- the program is told where the scripts are"
cat > "$WORK/hobnix" <<'FAKE'
#!/usr/bin/env bash
echo "scripts=${HS_SCRIPTS:-}" > "$WORK_LOG"
exit 0
FAKE
chmod +x "$WORK/hobnix"
WORK_LOG=$WORK/env.log $N "T" "m" >/dev/null 2>&1; check_eq "HS_SCRIPTS is the folder of the script" "scripts=$SCRIPTS" "$(cat "$WORK/env.log")"

echo "-- what the wrapper costs when the program is not there"
unset HOBNIX_BIN
block=$(sed -n '/^# >>> program first/,/^# <<< program first/p' "$SCRIPTS/notify.sh")
printf 'set -euo pipefail\n%s\n' "$block" > "$WORK/wrapper-only.sh"
start=$(date +%s%N); for _ in $(seq 100); do bash "$WORK/wrapper-only.sh" a b; done; with=$(( $(date +%s%N) - start ))
printf 'set -euo pipefail\n' > "$WORK/empty.sh"
start=$(date +%s%N); for _ in $(seq 100); do bash "$WORK/empty.sh" a b; done; without=$(( $(date +%s%N) - start ))
per_run_us=$(( (with - without) / 100 / 1000 ))
if [ "$per_run_us" -lt 5000 ]; then pass "the wrapper adds ${per_run_us} microseconds without the program"; else fail "the wrapper adds ${per_run_us} microseconds (more than 5 ms)"; fi

echo "-- the real program, if there is one"
bin=${REAL_HOBNIX_BIN:-}
if [ -n "$bin" ] && [ -x "$bin" ]; then
  export HOBNIX_BIN=$bin
  rm -f "$WORK/curl.log"
  rc=0; $N --category problem "Title" "Text" high >/dev/null 2>&1 || rc=$?
  check_eq "the real program: exit code" 0 "$rc"
  check_eq "the real program sends once, the script not again" 1 "$(sends)"
else
  echo "  skip  the real program (REAL_HOBNIX_BIN)"
fi
finish

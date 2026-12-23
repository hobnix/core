#!/usr/bin/env bash
# hs sys docker logs <app> [lines]: the Rust operation (rust:docker, hobnix_core::ops "docker logs") and scripts/docker.sh --logs side by side, over the
# same pretended Incus (HS_INCUS). The contract of the row is stdout and the exit code: stdout must be the same byte for byte; so must the exit
# code, except that a log that cannot be read ends with the exit code of the command inside for the script (what `docker compose` said) and with 1
# for the program. Both are checked as "not 0" and "no output". The words the program hands to `docker compose` are compared with the script's.
# Not compared: a locale other than C; an instance whose name starts with docker (the script's `incus list docker`).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v jq >/dev/null 2>&1 || { echo "  skip  needs jq (the script uses it)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings
mkdir -p "$HS_STATE_DIR" "$HS_SETTINGS_DIR"
W=$WORK/inc; mkdir -p "$W"

# A pretended incus; the files in $W say what is there: owner, status, ps-apps, log (what `docker compose logs` prints), fail-log; calls keeps
# the words of each `docker compose` call.
INCUS=$WORK/incus; cat > "$INCUS" <<SH
#!/usr/bin/env bash
W="$W"
have() { [ -f "\$W/owner" ]; }
case "\$1" in
  info) have && exit 0 || exit 1 ;;
  query) have || exit 1
    printf '{"name":"docker","config":{"user.hs.managed_by":"%s"}}\n' "\$(cat "\$W/owner")"; exit 0 ;;
  list)
    if [ "\$2" = -f ]; then   # list -f json (the program)
      have || { echo '[]'; exit 0; }
      printf '[{"name":"docker","status":"%s","config":{"user.hs.managed_by":"%s"},"expanded_devices":{},"snapshots":[]}]\n' "\$(cat "\$W/status")" "\$(cat "\$W/owner")"
    else   # list docker -f csv -c s (the script)
      have && { case "\$(cat "\$W/status")" in Running) echo RUNNING ;; *) echo STOPPED ;; esac; }
    fi; exit 0 ;;
  exec)
    shift; [ "\$1" = docker ] || exit 1; shift; [ "\$1" = -- ] && shift
    case "\$1 \$2" in
      "docker ps") cat "\$W/ps-apps" 2>/dev/null; exit 0 ;;
      "docker compose") echo "\$*" >> "\$W/calls"; [ -f "\$W/fail-log" ] && { echo "no such service" >&2; exit 17; }; cat "\$W/log" 2>/dev/null; exit 0 ;;
      sh*) exit 0 ;;
    esac ;;
esac
exit 1
SH
chmod +x "$INCUS"; export HS_INCUS=$INCUS

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 500) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 500) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <words after --logs...>: the same output and exit code; the calls of docker compose are the same
  local what=$1; shift
  rm -f "$W/calls"
  answer sh bash "$SCRIPTS/docker.sh" --logs "$@"
  [ -f "$W/calls" ] && mv "$W/calls" "$WORK/calls.sh" || : > "$WORK/calls.sh"
  answer rs "$bin" docker --logs "$@"
  [ -f "$W/calls" ] && mv "$W/calls" "$WORK/calls.rs" || : > "$WORK/calls.rs"
  same_answer "$what"
  check_eq "$what: the words given to docker compose" "$(cat "$WORK/calls.sh")" "$(cat "$WORK/calls.rs")"
}
up() { printf 'docker\n' > "$W/owner"; printf 'Running\n' > "$W/status"; }

echo "-- the log of an app"
up
printf 'web\trunning\t\ndb\texited\t\n' > "$W/ps-apps"
printf '2026-12-23T10:00:00Z web-1  | started\n2026-12-23T10:00:01Z web-1  | ready\n' > "$W/log"
compare "an app, the default lines" web
compare "an app, 5 lines" web 5
compare "an app, 2000 lines" web 2000
compare "an app, 0100 lines (written as given)" db 0100
compare "more words are not read" web 7 extra words
compare "an empty number of lines is the default" web ""
printf 'a log without an end of line' > "$W/log"
compare "a log that does not end with a newline" web
: > "$W/log"
compare "an empty log" web
printf 'caf\xc3\xa9 \xe2\x9c\x93 tab\there\n' > "$W/log"
compare "UTF-8 and a tab in the log" web

echo "-- what is refused: no output, exit 1"
refused() {   # refused <what> <words after --logs...>
  local what=$1; shift
  rm -f "$W/calls"
  answer sh bash "$SCRIPTS/docker.sh" --logs "$@"
  answer rs "$bin" docker --logs "$@"
  check_eq "$what: no output" "|" "$(cat "$WORK/sh.out")|$(cat "$WORK/rs.out")"
  check_eq "$what: exit codes" "1 1" "$(cat "$WORK/sh.rc") $(cat "$WORK/rs.rc")"
  check "$what: docker compose was not called" test ! -f "$W/calls"
}
refused "no app"
refused "an app that is not a child" other
refused "a name with capitals" Web
refused "a name that starts with a dash" -web
refused "a name with a dot" web.1
refused "a name of 42 characters" "$(printf 'a%.0s' $(seq 1 42))"
refused "0 lines" web 0
refused "2001 lines" web 2001
refused "lines that are no number" web ten
refused "a negative number" web -5
refused "too many digits" web 99999999999999999999999
printf 'x\n' > "$W/log"

echo "-- Docker off, stopped or foreign, a log that fails"
printf 'Stopped\n' > "$W/status"
refused "stopped" web
printf 'other\n' > "$W/owner"; printf 'Running\n' > "$W/status"
refused "an instance of another owner" web
rm -f "$W/owner"
refused "no instance" web
up; : > "$W/fail-log"
rm -f "$W/calls"
answer sh bash "$SCRIPTS/docker.sh" --logs web
answer rs "$bin" docker --logs web
check_eq "a failing docker compose: no output" "|" "$(cat "$WORK/sh.out")|$(cat "$WORK/rs.out")"
check "a failing docker compose: both exit with an error" test "$(cat "$WORK/sh.rc")" != 0 -a "$(cat "$WORK/rs.rc")" != 0
rm -f "$W/fail-log"

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker logs web 50
check_eq "the row runs hobnix docker --logs web 50" "docker --logs web 50" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  printf 'web\trunning\t\n' > "$W/ps-apps"; printf 'line\n' > "$W/log"
  answer sh bash "$SCRIPTS/docker.sh" --logs web 3
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker logs web 3
  same_answer "hs sys docker logs without the program runs docker.sh"
fi
finish

#!/usr/bin/env bash
# hs sys docker list and hs sys docker containers: the Rust operations (rust:docker, hobnix_core::ops "docker list" and "docker containers") and
# scripts/docker.sh --list and --containers side by side, over the same pretended Incus (HS_INCUS: a script that answers `info`, `query`, `list`
# and `exec` from files). The contract of the rows is stdout and the exit code: both must be the same, byte for byte (LC_ALL=C: the script sorts
# with `sort`, the program by bytes). Not compared, because the script differs or the row does not promise it:
#   - a locale other than C (the script's `sort` follows it);
#   - a port of more than 18 digits (awk shows a rounded number, the program the largest it can);
#   - `incus list docker` that also finds an instance whose name starts with docker (the script's `running`): the program asks for the exact name.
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

# A pretended incus. The files in $W say what is there: owner (user.hs.managed_by of docker, none = no such instance), status, ps-apps,
# ps-containers, kept (the output of the `ls` inside), and `fail-ps` / `fail-kept` make that call fail.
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
    case "\$1" in
      docker) case "\$*" in
        *'{{.Names}}'*) [ -f "\$W/fail-ps" ] && exit 1; cat "\$W/ps-containers" 2>/dev/null; exit 0 ;;
        *) [ -f "\$W/fail-ps" ] && exit 1; cat "\$W/ps-apps" 2>/dev/null; exit 0 ;;
      esac ;;
      sh) [ -f "\$W/fail-kept" ] && exit 1; cat "\$W/kept" 2>/dev/null; exit 0 ;;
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
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <verb: list|containers> <lines>
  local flag=--$2
  answer sh bash "$SCRIPTS/docker.sh" "$flag"
  answer rs "$bin" docker "$flag"
  same_answer "$1"
  check_eq "$1: lines and exit code" "$3 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
both() { compare "$1 (list)" list "$2"; compare "$1 (containers)" containers "$3"; }
reset() { rm -f "$W"/*; rm -f "$HS_STATE_DIR/docker-manager-legacy" "$HS_SETTINGS_DIR/dockerManager"; }
up() { printf 'docker\n' > "$W/owner"; printf 'Running\n' > "$W/status"; }

echo "-- Docker is not there, not ours or not running: no rows"
reset
both "no instance docker" 0 0
printf 'someone\n' > "$W/owner"; printf 'Running\n' > "$W/status"
both "an instance of another owner" 0 0
printf 'docker\n' > "$W/owner"; printf 'Stopped\n' > "$W/status"
both "stopped" 0 0
up; : > "$W/fail-ps"
both "docker ps fails" 0 0
rm "$W/fail-ps"
both "docker ps prints nothing" 0 0

echo "-- apps and containers"
up
printf 'web\trunning\t0.0.0.0:8080->80/tcp, :::8080->80/tcp\nweb\texited\t\ndb\texited\t5432/tcp\nzed\tcreated\t\n\texited\t\nBad\trunning\t\n' > "$W/ps-apps"
printf 'web-1\tweb\trunning\ndb-1\tdb\texited\nloose\t\trunning\nweb-2\tweb\t\n\t\t\n' > "$W/ps-containers"
both "projects, a loose container, an empty line" 3 4
printf 'a\texited\t\na\trunning\t\nb\trunning\t\nb\texited\t\n' > "$W/ps-apps"
both "any running container makes the app running" 2 4
printf 'p\trunning\t0.0.0.0:9000->9000/tcp, 0.0.0.0:80->80/tcp, :::80->80/tcp, 0.0.0.0:443->443/tcp, 0.0.0.0:8000-8010->8000-8010/tcp\nq\trunning\t127.0.0.1:0080->80/tcp, 0.0.0.0:80->80/tcp\nr\trunning\t[::]:3000->3000/udp\n' > "$W/ps-apps"
both "ports: sorted, once, a range is none, 080 and 80 are two" 3 4
printf 'onlyname\nwith\ttwo\n\n' > "$W/ps-apps"
both "lines with fewer fields" 2 4
printf 'z-1\tz\trunning\na-1\ta\texited\nA-1\t\tcreated\n_x\t\texited\nname\n' > "$W/ps-containers"
both "the order of containers (bytes)" 2 5

echo "-- the manager and apps that only have a folder"
printf 'arcane\trunning\t0.0.0.0:3552->3552/tcp\nweb\trunning\t\nportainer\trunning\t\n' > "$W/ps-apps"
both "no manager known" 3 5
printf 'arcane\n' > "$HS_SETTINGS_DIR/dockerManager"
both "the setting dockerManager hides arcane" 2 5
printf 'portainer\nsecond\n' > "$HS_STATE_DIR/docker-manager-legacy"
both "the legacy file wins" 2 5
: > "$HS_STATE_DIR/docker-manager-legacy"
both "an empty legacy file counts as none" 2 5
printf 'other\n' > "$HS_STATE_DIR/docker-manager-legacy"
both "a legacy word that is no manager hides nothing" 3 5
rm "$HS_STATE_DIR/docker-manager-legacy" "$HS_SETTINGS_DIR/dockerManager"
printf '/opt/apps/old/docker-compose.yml\n/shares/apps/stacks/web/docker-compose.yml\n/shares/apps/stacks/new_one/docker-compose.yml\n/shares/apps/recipes/rec/docker-compose.yml\n/shares/apps/recipes/old/docker-compose.yml\n/shares/apps/other/x/docker-compose.yml\n/opt/apps/Bad/docker-compose.yml\n/opt/apps/a/b/docker-compose.yml\nnoise\n' > "$W/kept"
both "folders with a compose file: stopped, once, only valid names" 6 5
printf 'arcane\n' > "$HS_SETTINGS_DIR/dockerManager"
printf '/opt/apps/arcane/docker-compose.yml\n/opt/apps/gone/docker-compose.yml\n' > "$W/kept"
both "a folder of the manager is no app" 3 5
: > "$W/fail-kept"
both "the folders cannot be listed" 2 5
rm "$W/fail-kept"
: > "$W/ps-apps"
both "folders only, no container" 1 5

echo "-- the rows"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker list
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker containers
check_eq "the rows run hobnix docker --list and --containers" "docker --list
docker --containers" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/docker.sh" --list
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker list
  same_answer "hs sys docker list without the program runs docker.sh"
fi
finish

#!/usr/bin/env bash
# hs sys docker health: the Rust operation (rust:docker, hobnix_core::ops "docker health") and scripts/docker.sh --health side by side, over the same
# pretended Incus (HS_INCUS), the same machine.toml (HS_MACHINE_FILE) and the same folders of the pools (HS_POOLS_ROOT, HS_BULK, HS_FAST). The
# contract of the row is stdout and the exit code: both must be the same, byte for byte. Not compared, because the script differs or the row does
# not promise it:
#   - a locale other than C;
#   - `incus list docker` that also finds an instance whose name starts with docker (the program asks for the exact name).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3 (the script reads machine.toml with it)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_BULK HS_FAST HS_DOCKER_APPS_ROOT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings HS_MACHINE_FILE=$WORK/machine.toml HS_POOLS_ROOT=$WORK/pools
export HS_BULK_TYPE_FILE=$WORK/none-bulk-type
mkdir -p "$HS_STATE_DIR" "$HS_SETTINGS_DIR" "$HS_POOLS_ROOT"
W=$WORK/inc; mkdir -p "$W"

# A pretended incus: the files in $W say what is there: owner, status, and `mounted` (the check inside answers yes).
INCUS=$WORK/incus; cat > "$INCUS" <<SH
#!/usr/bin/env bash
W="$W"
have() { [ -f "\$W/owner" ]; }
case "\$1" in
  info) have && exit 0 || exit 1 ;;
  query) have || exit 1
    printf '{"name":"docker","config":{"user.hs.managed_by":"%s"}}\n' "\$(cat "\$W/owner")"; exit 0 ;;
  list)
    if [ "\$2" = -f ]; then
      have || { echo '[]'; exit 0; }
      printf '[{"name":"docker","status":"%s","config":{"user.hs.managed_by":"%s"},"expanded_devices":{},"snapshots":[]}]\n' "\$(cat "\$W/status")" "\$(cat "\$W/owner")"
    else
      have && { case "\$(cat "\$W/status")" in Running) echo RUNNING ;; *) echo STOPPED ;; esac; }
    fi; exit 0 ;;
  exec)
    shift; [ "\$1" = docker ] || exit 1; shift; [ "\$1" = -- ] && shift
    case "\$1" in
      sh) echo "\$*" >> "\$W/asked"; [ -f "\$W/mounted" ] && exit 0 || exit 1 ;;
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
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <the three states, as in the output>
  answer sh bash "$SCRIPTS/docker.sh" --health
  answer rs "$bin" docker --health
  same_answer "$1"
  check_eq "$1: the states and exit code" "$2 0" "$(cut -f2 "$WORK/sh.out" | tr '\n' ' ' | sed 's/ $//') $(cat "$WORK/sh.rc")"
}
reset() {
  rm -f "$W/owner" "$W/status" "$W/mounted" "$W/asked" "$HS_MACHINE_FILE"
  rm -rf "$HS_POOLS_ROOT" "$WORK/bulk" "$WORK/fast"; mkdir -p "$HS_POOLS_ROOT"
  unset HS_BULK HS_FAST HS_DOCKER_APPS_ROOT
}
up() { printf 'docker\n' > "$W/owner"; printf 'Running\n' > "$W/status"; }
pools() { printf '[pools.tank]\nrole = "data"\nkind = "zfs"\n[pools.nvme]\nrole = "apps"\nkind = "zfs"\n' > "$HS_MACHINE_FILE"; }

echo "-- Docker is not there or not ours: all off"
reset; pools
compare "no instance docker" "off off off"
printf 'someone\n' > "$W/owner"; printf 'Running\n' > "$W/status"
compare "not owned" "off off off"

echo "-- ours: the container, the share and the mount"
reset; pools; up; mkdir -p "$HS_POOLS_ROOT/nvme/shares/apps"; : > "$W/mounted"
compare "all well" "ok ok ok"
rm -f "$W/mounted"
compare "not mounted" "ok ok fail"
: > "$W/mounted"; printf 'Stopped\n' > "$W/status"
compare "stopped" "fail ok off"
printf 'Running\n' > "$W/status"; rm -rf "$HS_POOLS_ROOT/nvme/shares/apps"
compare "no share apps" "ok fail ok"
mkdir -p "$HS_POOLS_ROOT/tank/shares/apps"
compare "the share apps is on the data pool" "ok fail ok"
rm -rf "$HS_POOLS_ROOT/tank/shares/apps"; mkdir -p "$HS_POOLS_ROOT/nvme/sensitive/apps"
compare "the share apps in sensitive" "ok ok ok"
mkdir -p "$HS_POOLS_ROOT/tank/sensitive/apps"
compare "on both: the data pool is asked first" "ok fail ok"
: > "$HS_POOLS_ROOT/nvme/shares/apps.file"; rm -rf "$HS_POOLS_ROOT/tank"; : > "$HS_POOLS_ROOT/tank"
compare "a file is no folder" "ok ok ok"

echo "-- the knob of the mount point, the legacy pools"
export HS_DOCKER_APPS_ROOT=/srv/apps; rm -f "$W/asked"
compare "another mount point" "ok ok ok"
check_eq "both sides asked the container about /srv/apps" "2" "$(grep -c 'sh /srv/apps$' "$W/asked")"
unset HS_DOCKER_APPS_ROOT
reset; up; : > "$W/mounted"
export HS_BULK=$WORK/bulk HS_FAST=$WORK/fast; mkdir -p "$WORK/fast/shares/apps"
compare "no machine.toml: legacy fast" "ok ok ok"
rm -rf "$WORK/fast/shares/apps"; mkdir -p "$WORK/bulk/shares/apps"
compare "legacy bulk holds the share" "ok fail ok"
printf 'pools = {}\n' > "$HS_MACHINE_FILE"; mkdir -p "$WORK/fast/shares/apps"
compare "no pool at all" "ok fail ok"

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker health
check_eq "the row runs hobnix docker --health" "docker --health" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/docker.sh" --health
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker health
  same_answer "hs sys docker health without the program runs docker.sh"
fi
finish

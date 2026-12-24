#!/usr/bin/env bash
# hs sys docker status: the Rust operation (rust:docker, hobnix_core::ops "docker status") and scripts/docker.sh --status side by side, over the same
# pretended Incus (HS_INCUS), settings, capability list and state folder. The contract of the row is stdout and the exit code: both must be the same,
# byte for byte. Not compared, because the script differs or the row does not promise it:
#   - a locale other than C;
#   - a memory or cpu value of more than 18 digits;
#   - the script's `incus list docker`, which also finds an instance whose name starts with docker (the program asks for the exact name);
#   - an address of the container that is not on eth0 (both say none).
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
export HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings HS_ETC_DIR=$WORK/etc HS_CAPABILITIES_FILE=$WORK/capabilities
export HS_CAPABILITIES_TSV=$WORK/none.tsv HS_CAPABILITIES_TSV_OVERLAY=$WORK/none-overlay.tsv
mkdir -p "$HS_STATE_DIR" "$HS_SETTINGS_DIR" "$HS_ETC_DIR"
W=$WORK/inc; mkdir -p "$W"

# A pretended incus; the files in $W say what is there: owner, status, addr (the addresses of eth0, one per line), idmap, ps-apps, kept.
INCUS=$WORK/incus; cat > "$INCUS" <<SH
#!/usr/bin/env bash
W="$W"
have() { [ -f "\$W/owner" ]; }
case "\$1" in
  info) have && exit 0 || exit 1 ;;
  query) have || exit 1
    printf '{"name":"docker","config":{"user.hs.managed_by":"%s"}}\n' "\$(cat "\$W/owner")"; exit 0 ;;
  config) [ "\$2 \$3 \$4" = "get docker raw.idmap" ] || exit 1; have || exit 1; cat "\$W/idmap" 2>/dev/null; exit 0 ;;
  list)
    if [ "\$2" = -f ]; then   # list -f json (the program)
      have || { echo '[]'; exit 0; }
      addrs='[]'; [ -s "\$W/addr" ] && addrs=\$(jq -R -s -c 'split("\n") | map(select(length > 0) | {family: (if contains(":") then "inet6" else "inet" end), address: .})' "\$W/addr")
      printf '[{"name":"docker","status":"%s","config":{"user.hs.managed_by":"%s"},"expanded_devices":{},"snapshots":[],"state":{"network":{"eth0":{"addresses":%s}}}}]\n' "\$(cat "\$W/status")" "\$(cat "\$W/owner")" "\$addrs"
    elif [ "\$4" = csv ] && [ "\$6" = 4 ]; then   # list docker -f csv -c 4 (the script)
      have && [ -f "\$W/addr" ] && { printf '"'; awk '{ printf "%s%s (eth0)", (NR > 1 ? "\n" : ""), \$0 }' "\$W/addr"; printf '"\n'; }
    else   # list docker -f csv -c s
      have && { case "\$(cat "\$W/status")" in Running) echo RUNNING ;; *) echo STOPPED ;; esac; }
    fi; exit 0 ;;
  exec)
    shift; [ "\$1" = docker ] || exit 1; shift; [ "\$1" = -- ] && shift
    case "\$1" in
      docker) cat "\$W/ps-apps" 2>/dev/null; exit 0 ;;
      sh) cat "\$W/kept" 2>/dev/null; exit 0 ;;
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
compare() {   # compare <what>: eleven lines each
  answer sh bash "$SCRIPTS/docker.sh" --status
  answer rs "$bin" docker --status
  same_answer "$1"
  check_eq "$1: lines and exit code" "11 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
up() { printf 'docker\n' > "$W/owner"; printf 'Running\n' > "$W/status"; }
setting() { printf '%s\n' "$2" > "$HS_SETTINGS_DIR/$1"; }

echo "-- no container, someone else's container, a stopped one"
compare "no instance"
printf 'other\n' > "$W/owner"; printf 'Running\n' > "$W/status"
compare "an instance of another owner"
printf 'docker\n' > "$W/owner"; printf 'Stopped\n' > "$W/status"
compare "ours and stopped"
echo docker > "$WORK/capabilities"
compare "ours, stopped, the capability is on"
printf 'docker\n' > "$HS_STATE_DIR/capabilities-off"
compare "the capability is switched off"
rm -f "$HS_STATE_DIR/capabilities-off"

echo "-- running: address, apps, mapped user"
up; printf '10.1.2.3\nfd00::5\n' > "$W/addr"
compare "running with an address"
printf 'uid 1000 1001\ngid 100 100\n' > "$W/idmap"
compare "a mapped user"
printf 'gid 100 100\n' > "$W/idmap"
compare "a map with one line"
printf 'uid 1000 1001\nuid 1000 5\ngid 100 users\ngid 100 7\nuid 1000 x\n' > "$W/idmap"
compare "the first good line of each wins"
printf 'web\trunning\t\ndb\texited\t\n' > "$W/ps-apps"; printf '/opt/apps/old/docker-compose.yml\n' > "$W/kept"
compare "three apps"
rm -f "$W/addr"
compare "no address"

echo "-- manager, size, memory and cpus"
setting dockerManager arcane
compare "the setting dockerManager"
printf 'portainer\n' > "$HS_STATE_DIR/docker-manager-legacy"
compare "the legacy file wins"
rm -f "$HS_STATE_DIR/docker-manager-legacy" "$HS_SETTINGS_DIR/dockerManager"
mkdir -p "$HS_STATE_DIR/packages/current/portainer" "$HS_STATE_DIR/packages/current/arcane"
printf 'name = "arcane"\nprovides = ["docker-manager"]\n' > "$HS_STATE_DIR/packages/current/arcane/package.toml"
compare "arcane provides a manager"
printf 'name = "portainer"\nprovides = ["docker-manager"]\n' > "$HS_STATE_DIR/packages/current/portainer/package.toml"
compare "portainer comes first"
printf 'x\n' > "$HS_STATE_DIR/packages/current/portainer/package.toml"
compare "portainer provides none"
for size in s m l xl ""; do setting dockerSize "$size"; compare "size '$size'"; done
setting dockerSize s; setting dockerMemory 3000; setting dockerCpus 6
compare "memory and cpus set"
setting dockerMemory 0; setting dockerCpus 007
compare "memory 0 is none, cpus 007"
setting dockerMemory 12a; setting dockerCpus -3
compare "memory and cpus that are no digits"
setting dockerMemory ""; setting dockerCpus ""
compare "empty memory and cpus"

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker status
check_eq "the row runs hobnix docker --status" "docker --status" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/docker.sh" --status
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker status
  same_answer "hs sys docker status without the program runs docker.sh"
fi
finish

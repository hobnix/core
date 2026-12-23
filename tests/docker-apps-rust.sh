#!/usr/bin/env bash
# hs sys docker apps: the Rust operation (rust:docker, hobnix_core::ops "docker apps") and scripts/docker.sh --apps side by side, over the same
# pretended Incus (HS_INCUS). The fake answers the one `sh -c` the apps call makes with the file apps-raw (what the shell inside the container
# prints), so what is compared is how both sides make rows of it. The shell inside the container itself runs only on a server (hardware test step).
# The contract of the row is stdout and the exit code: both must be the same, byte for byte. Not compared, because the script differs or the
# row does not promise it:
#   - a locale other than C (the script's `sort` follows it);
#   - a port of more than 18 digits, an image or a hash made of digits only (awk compares those as numbers);
#   - `incus list docker` that also finds an instance whose name starts with docker (the script's `running`).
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
      addrs='[]'; [ -s "\$W/addr" ] && addrs=\$(jq -R -s -c 'split("\n") | map(select(length > 0) | {family: "inet", address: .})' "\$W/addr")
      printf '[{"name":"docker","status":"%s","config":{"user.hs.managed_by":"%s"},"expanded_devices":{},"snapshots":[],"state":{"network":{"eth0":{"addresses":%s}}}}]\n' "\$(cat "\$W/status")" "\$(cat "\$W/owner")" "\$addrs"
    elif [ "\$4" = csv ] && [ "\$6" = 4 ]; then
      have && [ -f "\$W/addr" ] && { printf '"'; awk '{ printf "%s%s (eth0)", (NR > 1 ? "\n" : ""), \$0 }' "\$W/addr"; printf '"\n'; }
    else
      have && { case "\$(cat "\$W/status")" in Running) echo RUNNING ;; *) echo STOPPED ;; esac; }
    fi; exit 0 ;;
  exec)
    shift; [ "\$1" = docker ] || exit 1; shift; [ "\$1" = -- ] && shift
    case "\$1" in
      sh) [ -f "\$W/fail" ] && exit 1; cat "\$W/apps-raw" 2>/dev/null; exit 0 ;;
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
compare() {   # compare <what> <lines>
  answer sh bash "$SCRIPTS/docker.sh" --apps
  answer rs "$bin" docker --apps
  same_answer "$1"
  check_eq "$1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
reset() { rm -f "$W/owner" "$W/status" "$W/addr" "$W/apps-raw" "$W/fail" "$HS_STATE_DIR/docker-manager-legacy" "$HS_SETTINGS_DIR/dockerManager"; }
up() { printf 'docker\n' > "$W/owner"; printf 'Running\n' > "$W/status"; }
ps() {   # ps <project> <state> <ports> <image> <hash> <service> <name> <oneoff>
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$@" >> "$W/apps-raw"
}
marker() { printf '__HS_MARKER_%s__\n' "$1" >> "$W/apps-raw"; }
line() { printf '%s\n' "$1" >> "$W/apps-raw"; }
tab() { printf '%s\t%s\t%s\n' "$@" >> "$W/apps-raw"; }
markers() {   # the markers with no paths under them
  for m in WEBUI DIR COMPOSE STACKS RECIPES RECIPECOMPOSE FILES; do marker "$m"; done
}

echo "-- Docker is not there, not ours, stopped or not answering: no rows"
reset
compare "no instance docker" 0
printf 'someone\n' > "$W/owner"; printf 'Running\n' > "$W/status"; ps web running "" nginx "" web web-1 False; markers
compare "not owned" 0
up; printf 'Stopped\n' > "$W/status"
compare "stopped" 0
printf 'Running\n' > "$W/status"; : > "$W/fail"
compare "the script inside fails" 0
reset; up
compare "no output at all" 0

echo "-- containers of apps"
reset; up; printf '10.0.0.5\n' > "$W/addr"
ps web running "0.0.0.0:8080->80/tcp, :::8080->80/tcp" nginx:1 h1 web web-1 False
ps web running "0.0.0.0:9090->90/tcp" redis:7 h2 db web-db-1 False
ps blog exited "" ghost:5 h3 blog blog-1 False
ps mix running "" busybox h4 a mix-a-1 False
ps mix exited "" busybox h5 b mix-b-1 False
ps made created "" alpine h6 c made-c-1 False
markers
compare "state running, partial, exited, created and ports" 4
reset; up; printf '10.0.0.5\n' > "$W/addr"
ps web running "0.0.0.0:80->80/tcp, 0.0.0.0:8443->443/tcp, 0.0.0.0:21->21/tcp" "z/img:1" h1 web web-1 False
ps web running "0.0.0.0:80->80/tcp" "a/img:2" h2 db web-2 False
ps web running "" "z/img:1" h3 web web-3 False
markers
compare "ports sorted by number, images sorted and unique" 1
reset; up
ps web running "" nginx h1 web web-1 False
markers
compare "no address" 1
reset; up; printf '10.0.0.5\n' > "$W/addr"
ps web running "" nginx h1 web web-1 False
ps web exited "" busybox "" run web-run-1 True
markers
compare "a one-off run is a container but not a service" 1

echo "-- unmanaged containers and names that are no app"
reset; up; printf '10.0.0.5\n' > "$W/addr"
ps "" running "0.0.0.0:53->53/udp" pihole:1 "" "" pihole ""
ps "" exited "" curl "" "" tool ""
ps "" running "" x "" "" "" ""
ps "Bad_Name" running "" nginx h1 web bad-1 False
ps "-lead" running "" nginx h1 web lead-1 False
ps web running "" nginx h1 web web-1 False
ps "" running "" busybox "" "" web ""
markers
compare "unmanaged, bad names, and an unmanaged one named like an app" 3
printf 'arcane\n' > "$HS_SETTINGS_DIR/dockerManager"
ps arcane running "" arcane h9 arcane arcane-1 False
compare "the manager is left out (setting)" 3
printf 'portainer\n' > "$HS_STATE_DIR/docker-manager-legacy"
ps portainer running "" portainer h9 portainer portainer-1 False
compare "the manager is left out (old file)" 3

echo "-- folders: managed, stopped and new apps"
reset; up; printf '10.0.0.5\n' > "$W/addr"
ps web running "" nginx h1 web web-1 False
ps blog running "" ghost h2 blog blog-1 False
ps old running "" busybox h3 old old-1 False
ps plain running "" busybox h4 plain plain-1 False
ps rec running "" busybox h5 rec rec-1 False
marker WEBUI; line "/opt/apps/blog/.hs-webui"; line "/opt/apps/blog/x/.hs-webui"
marker DIR; line "/opt/apps/old/"; line "/opt/apps/blog/"; line "/opt/apps/Big/"
marker COMPOSE; line "/opt/apps/old/docker-compose.yml"; line "/opt/apps/kept/docker-compose.yml"; line "/opt/apps/a/b/docker-compose.yml"
marker STACKS; line "/shares/apps/stacks/web/docker-compose.yml"; line "/shares/apps/stacks/sleeping/docker-compose.yml"
marker RECIPES; line "/shares/apps/recipes/rec/"; line "/shares/apps/recipes/rec2/"
marker RECIPECOMPOSE; line "/shares/apps/recipes/rec/docker-compose.yml"; line "/shares/apps/recipes/rec2/docker-compose.yml"
marker FILES
compare "web, recipe, legacy and other; apps with a compose file and no container" 8
printf 'sleeping\n' > "$HS_SETTINGS_DIR/dockerManager"
compare "a setting that names no manager leaves every app in" 8

echo "-- what compose said of the files"
reset; up; printf '10.0.0.5\n' > "$W/addr"
ps same running "" nginx hs1 web same-1 False
ps same running "" redis hs2 db same-2 False
ps chg running "" nginx hc1 web chg-1 False
ps chg running "" redis hc2 db chg-2 False
ps unk running "" nginx "" web unk-1 False
ps unk2 running "" nginx hx web unk2-1 False
ps bad running "" nginx hb web bad-1 False
ps brk running "" nginx hb web brk-1 False
ps oneoff running "" nginx "" run oneoff-1 True
markers
tab same web hs1; tab same db hs2
tab chg web hc1; tab chg db OTHER
tab unk web NEW
printf 'unk2\tunknown\n' >> "$W/apps-raw"
printf 'bad\tinvalid\n' >> "$W/apps-raw"
printf 'brk\tunknown\n' >> "$W/apps-raw"
printf 'fresh\tinvalid\n' >> "$W/apps-raw"
printf 'fresh2\tunknown\n' >> "$W/apps-raw"
printf 'gone\tweb\tgh\n' >> "$W/apps-raw"
printf 'oneoff\tweb\tzz\n' >> "$W/apps-raw"
compare "same, changed, unknown hash, unknown, invalid" 7
{ marker STACKS; line "/shares/apps/stacks/fresh/docker-compose.yml"; line "/shares/apps/stacks/fresh2/docker-compose.yml"; line "/shares/apps/stacks/gone/docker-compose.yml"; } >> "$W/apps-raw"
compare "an app with files and no container: new, invalid, unknown" 10

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker apps
check_eq "the row runs hobnix docker --apps" "docker --apps" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/docker.sh" --apps
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker apps
  same_answer "hs sys docker apps without the program runs docker.sh"
fi
finish

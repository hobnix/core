#!/usr/bin/env bash
# hs sys docker registries: the Rust operation (rust:docker-registry, hobnix_core::ops "docker registries") and scripts/docker-registry-change.sh --list
# side by side, over the same state folder, the same vault folder and the same pretended Incus (HS_INCUS: its one `sh -c` answers with the file
# apps-raw, what the shell inside the container prints; the script asks docker.sh --apps, the program the same shell). The contract of the row is stdout
# and the exit code: both must be the same, byte for byte. A token of each kind is made with a canary text in it: no output, of either side, may hold
# the canary. Not compared, because the script differs or the row does not promise it:
#   - a locale other than C (the script's `sort` follows it);
#   - an image or a hash made of digits only (awk compares those as numbers).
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_VAULT_OPEN HS_DOCKER_SH HS_DOCKER_SKIP_CHECK
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_SCRIPTS=$SCRIPTS
export HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings HS_VAULT_DIR=$WORK/vault
mkdir -p "$HS_STATE_DIR" "$HS_SETTINGS_DIR" "$HS_VAULT_DIR"
W=$WORK/inc; mkdir -p "$W"
CANARY=ghp_"CANARYtokenDONOTPRINT0123456789"   # split: the leak scan must not read a token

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
      printf '[{"name":"docker","status":"%s","config":{"user.hs.managed_by":"%s"},"expanded_devices":{},"snapshots":[],"state":{"network":{"eth0":{"addresses":[]}}}}]\n' "\$(cat "\$W/status")" "\$(cat "\$W/owner")"
    elif [ "\$4" = csv ] && [ "\$6" = 4 ]; then :
    else have && { case "\$(cat "\$W/status")" in Running) echo RUNNING ;; *) echo STOPPED ;; esac; }
    fi; exit 0 ;;
  exec)
    shift; [ "\$1" = docker ] || exit 1; shift; [ "\$1" = -- ] && shift
    case "\$1" in
      sh) cat "\$W/apps-raw" 2>/dev/null; exit 0 ;;
    esac ;;
esac
exit 1
SH
chmod +x "$INCUS"; export HS_INCUS=$INCUS

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 30 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <lines>
  answer sh bash "$SCRIPTS/docker-registry-change.sh" --list
  answer rs "$bin" docker-registry --list
  same_answer "$1"
  check_eq "$1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
  if cat "$WORK/sh.out" "$WORK/sh.err" "$WORK/rs.out" "$WORK/rs.err" | grep -qF "$CANARY"; then fail "$1: a token was printed"; else pass "$1: no token printed"; fi
}
reset() {
  rm -f "$W/owner" "$W/status" "$W/apps-raw" "$HS_STATE_DIR/docker-registries.tsv" "$HS_STATE_DIR/vault-uuid" "$HS_STATE_DIR"/docker-registry-*
  rm -f "$HS_VAULT_DIR/secrets/"* 2>/dev/null || true
  mkdir -p "$HS_VAULT_DIR/secrets"
}
up() { printf 'docker\n' > "$W/owner"; printf 'Running\n' > "$W/status"; }
ps() { printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$@" >> "$W/apps-raw"; }
markers() { for m in WEBUI DIR COMPOSE STACKS RECIPES RECIPECOMPOSE FILES; do printf '__HS_MARKER_%s__\n' "$m" >> "$W/apps-raw"; done; }
token() { printf '%s' "$CANARY" > "$HS_STATE_DIR/docker-registry-$1"; }

echo "-- no list, an empty list"
reset; up; markers
compare "no file" 0
: > "$HS_STATE_DIR/docker-registries.tsv"
compare "an empty file" 0
printf '\n\n' > "$HS_STATE_DIR/docker-registries.tsv"
compare "only empty lines" 0

echo "-- the logins, their state and the apps that use them"
reset; up
ps paperless running "" "ghcr.io/me/app:1" h1 web paperless-1 False
ps paperless running "" "nginx:latest" h2 web2 paperless-2 False
ps blog running "" "ghcr.io/me/blog" h3 web blog-1 False
ps blog2 running "" "ghcr.io" h4 web blog2-1 False
ps plain running "" "library/alpine" h5 web plain-1 False
ps priv running "" "registry.example:5000/x/y:2" h6 web priv-1 False
markers
printf 'ghcr.io\twolf\ndocker.io\tu2\nquay.io\nregistry.example:5000\tx\n' > "$HS_STATE_DIR/docker-registries.tsv"
token ghcr.io; token docker.io; token registry.example:5000
compare "ok, missing, no user, a port in the host" 4
printf 'ghcr.io\twolf\nghcr.io\twolf\n\t\nbare\n\tlead\tlead-user\nmany\t\ttabs\t\n' > "$HS_STATE_DIR/docker-registries.tsv"
compare "a duplicate, empty lines, a leading tab, a run of tabs" 5
printf 'b.example\tu\na.example\tu\nB.example\tu\n' > "$HS_STATE_DIR/docker-registries.tsv"
compare "sorted as bytes" 3

echo "-- locked: a link into a vault that is closed"
reset; up; markers
printf 'ghcr.io\twolf\ndocker.io\tu2\nquay.io\tq\n' > "$HS_STATE_DIR/docker-registries.tsv"
printf '%s' "$CANARY" > "$HS_VAULT_DIR/secrets/docker-registry-ghcr.io"
ln -s "$HS_VAULT_DIR/secrets/docker-registry-ghcr.io" "$HS_STATE_DIR/docker-registry-ghcr.io"
ln -s "$HS_VAULT_DIR/secrets/gone" "$HS_STATE_DIR/docker-registry-docker.io"
compare "a link that can be followed, one that leads nowhere, no vault" 3
echo uuid > "$HS_STATE_DIR/vault-uuid"
compare "the same with a vault that is closed" 3
export HS_VAULT_OPEN=1
compare "the same with a vault that is open" 3
unset HS_VAULT_OPEN
rm -f "$HS_VAULT_DIR/secrets/docker-registry-ghcr.io"
compare "a link whose secret is gone, vault closed" 3

echo "-- Docker off or not answering: no app uses a registry"
reset; markers
printf 'ghcr.io\twolf\n' > "$HS_STATE_DIR/docker-registries.tsv"; token ghcr.io
compare "no container docker" 1
up; printf 'Stopped\n' > "$W/status"
compare "Docker stopped" 1

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker registries
check_eq "the row runs hobnix docker-registry --list" "docker-registry --list" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/docker-registry-change.sh" --list
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker registries
  same_answer "hs sys docker registries without the program runs docker-registry-change.sh"
fi
finish

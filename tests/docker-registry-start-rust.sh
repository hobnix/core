#!/usr/bin/env bash
# hs sys docker-registry start remove: the Rust change (rust:docker-registry, hobnix_core::ops "docker-registry remove", inline) and
# scripts/docker-registry-change.sh start side by side. Each side starts from the same files (the list, the tokens, the vault folder) and must
# leave the same stdout, the same exit code and the same files, byte for byte (the vault state of a closed vault, a link into the vault, a link
# that leads nowhere included). A canary token is in the files and must appear in no output. The `--internal` shapes of the script are tried
# directly: only `--internal forget <host>` works, every other shape is refused and changes nothing; the public shapes keep their answers.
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
export HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings HS_VAULT_DIR=$WORK/vault HS_ETC_DIR=$WORK/etc HS_CAPABILITIES_FILE=$WORK/capabilities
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
reset() {
  rm -f "$W/owner" "$W/status" "$W/apps-raw" "$HS_STATE_DIR/docker-registries.tsv" "$HS_STATE_DIR/vault-uuid" "$HS_STATE_DIR"/docker-registry-*
  rm -f "$HS_VAULT_DIR/secrets/"* 2>/dev/null || true
  mkdir -p "$HS_VAULT_DIR/secrets"
}
up() { printf 'docker\n' > "$W/owner"; printf 'Running\n' > "$W/status"; }
ps() { printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$@" >> "$W/apps-raw"; }
markers() { for m in WEBUI DIR COMPOSE STACKS RECIPES RECIPECOMPOSE FILES; do printf '__HS_MARKER_%s__\n' "$m" >> "$W/apps-raw"; done; }
token() { printf '%s' "$CANARY" > "$HS_STATE_DIR/docker-registry-$1"; }

snap() {   # every file, link and folder of the state and the vault folder, with the content sum of the files
  { find "$HS_STATE_DIR" "$HS_VAULT_DIR" -mindepth 1 -printf '%p %y %l\n' | sort
    find "$HS_STATE_DIR" "$HS_VAULT_DIR" -type f ! -name 'state.db*' -exec cksum {} + | sort; } 2>/dev/null   # state.db: the log of hs.sh, not the change
}
fixture() {   # fixture <kind>: the same files for each side
  reset; up; dockeron; markers
  printf 'ghcr.io\twolf\nquay.io\tu\n' > "$HS_STATE_DIR/docker-registries.tsv"
  case "$1" in
    plain) token ghcr.io; token quay.io ;;
    vault) echo uuid > "$HS_STATE_DIR/vault-uuid"
      printf '%s\n' "$CANARY" > "$HS_VAULT_DIR/secrets/docker-registry-ghcr.io"
      ln -s "$HS_VAULT_DIR/secrets/docker-registry-ghcr.io" "$HS_STATE_DIR/docker-registry-ghcr.io"; token quay.io ;;
    dangling) echo uuid > "$HS_STATE_DIR/vault-uuid"
      ln -s "$HS_VAULT_DIR/secrets/gone" "$HS_STATE_DIR/docker-registry-ghcr.io"; token quay.io ;;
    notoken) token quay.io ;;
  esac
}
both() {   # both <what> <fixture> <command words>: the same stdout, exit code and files after the script and after the program
  local what=$1 kind=$2; shift 2
  fixture "$kind"; answer sh bash "$SCRIPTS/docker-registry-change.sh" "$@"; snap > "$WORK/sh.snap"
  fixture "$kind"; answer rs "$bin" docker-registry "$@"; snap > "$WORK/rs.snap"
  same_answer "$what"
  if cmp -s "$WORK/sh.snap" "$WORK/rs.snap"; then pass "same files: $what"; else fail "files differ: $what: $(diff "$WORK/sh.snap" "$WORK/rs.snap" | head -c 600)"; fi
  if cat "$WORK/sh.out" "$WORK/sh.err" "$WORK/rs.out" "$WORK/rs.err" | grep -qF "$CANARY"; then fail "$what: a token was printed"; else pass "$what: no token printed"; fi
}
codes() { check_eq "$1" "$2" "$(head -n 3 "$WORK/rs.out" | tr '\n' '|') rc $(cat "$WORK/rs.rc")"; }
dockeron() { echo docker > "$WORK/capabilities"; mkdir -p "$WORK/etc"; }
unset HS_VAULT_OPEN

echo "-- the removal"
both "remove, plain files" plain start remove ghcr.io --confirm ghcr.io
codes "remove: done" "status	done| rc 0"
check_eq "the login and its token are gone, the other stays" "quay.io	u" "$(cat "$HS_STATE_DIR/docker-registries.tsv")"
[ ! -e "$HS_STATE_DIR/docker-registry-ghcr.io" ] && [ -e "$HS_STATE_DIR/docker-registry-quay.io" ] && pass "token files" || fail "token files"
both "remove, no token file, only the line" notoken start remove ghcr.io --confirm ghcr.io
both "remove, a --user is read and ignored" plain start remove ghcr.io --user x --confirm ghcr.io
both "remove, the second login" plain start remove quay.io --confirm quay.io
export HS_VAULT_OPEN=1
both "remove, a link into an open vault" vault start remove ghcr.io --confirm ghcr.io
[ ! -e "$HS_VAULT_DIR/secrets/docker-registry-ghcr.io" ] && [ ! -L "$HS_STATE_DIR/docker-registry-ghcr.io" ] && pass "the link and what it led to are gone" || fail "the link and what it led to are gone"
both "remove, a dangling link, vault open" dangling start remove ghcr.io --confirm ghcr.io
unset HS_VAULT_OPEN

echo "-- refusals change nothing"
both "no confirmation (vault)" vault start remove ghcr.io
both "wrong confirmation (vault)" vault start remove ghcr.io --confirm quay.io
both "an empty confirmation (vault)" vault start remove ghcr.io --confirm ""
both "no confirmation" plain start remove ghcr.io
both "wrong confirmation" plain start remove ghcr.io --confirm quay.io
both "an empty confirmation" plain start remove ghcr.io --confirm ""
codes "confirm.missing" "status	refused|reason	The name did not match. Nothing was removed.|code	confirm.missing| rc 1"
both "a closed vault, the token is a link into it" vault start remove ghcr.io --confirm ghcr.io
codes "vault.locked" "status	refused|reason	The vault is closed: the token for ghcr.io is in it.|fix	hs vault open| rc 1"
both "a closed vault, a dangling link" dangling start remove ghcr.io --confirm ghcr.io
both "a closed vault, a login without a link" vault start remove quay.io --confirm quay.io
both "an unknown login" plain start remove other.io --confirm other.io
both "a bad address" plain start remove Bad_Host --confirm Bad_Host
both "a bad address, confirmation of another host" plain start remove Bad_Host --confirm ghcr.io
rm -f "$WORK/capabilities"
both "Docker off" plain start remove ghcr.io --confirm ghcr.io
dockeron
printf 'Stopped\n' > "$W/status"
both "Docker stopped" plain start remove ghcr.io --confirm ghcr.io
up

echo "-- every other shape is the script's"
both "no host" plain start remove
both "--confirm without a value" plain start remove ghcr.io --confirm
both "--user without a value" plain start remove ghcr.io --user
both "an unknown option" plain start remove ghcr.io --evil x
both "a stray word" plain start remove ghcr.io x
both "an unknown action" plain start frobnicate ghcr.io
both "list is unchanged" plain list
both "the old remove for people without a terminal" plain remove ghcr.io

echo "-- the internal shapes of the script"
for words in "--internal" "--internal forget" "--internal forget Bad_Host" "--internal forget ghcr.io extra" "--internal store ghcr.io wolf" "--internal frobnicate x"; do
  read -ra shape <<<"$words"
  fixture plain; before=$(snap); answer sh bash "$SCRIPTS/docker-registry-change.sh" "${shape[@]}"
  rc=$(cat "$WORK/sh.rc"); [ "$rc" != 0 ] && pass "refused ($rc): $words" || fail "not refused: $words"
  check_eq "nothing changed: $words" "$before" "$(snap)"
done
fixture plain; answer sh bash "$SCRIPTS/docker-registry-change.sh" forget ghcr.io
[ "$(cat "$WORK/sh.rc")" != 0 ] && [ -e "$HS_STATE_DIR/docker-registry-ghcr.io" ] && pass "forget without --internal is not a command" || fail "forget without --internal is not a command"
fixture plain; answer sh bash "$SCRIPTS/docker-registry-change.sh" --internal forget ghcr.io
[ "$(cat "$WORK/sh.rc")" = 0 ] && [ ! -e "$HS_STATE_DIR/docker-registry-ghcr.io" ] && pass "--internal forget <host> forgets" || fail "--internal forget <host> forgets"

echo "-- the rows"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker-registry start remove ghcr.io --confirm ghcr.io
check_eq "the start row runs hobnix docker-registry start remove ghcr.io --confirm ghcr.io" "docker-registry start remove ghcr.io --confirm ghcr.io" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  fixture plain; answer sh bash "$SCRIPTS/docker-registry-change.sh" start remove ghcr.io --confirm ghcr.io; snap > "$WORK/sh.snap"
  fixture plain; answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker-registry start remove ghcr.io --confirm ghcr.io; snap > "$WORK/rs.snap"
  same_answer "hs sys docker-registry start without the program runs docker-registry-change.sh"
  cmp -s "$WORK/sh.snap" "$WORK/rs.snap" && pass "the fallback leaves the same files" || fail "the fallback leaves other files: $(diff "$WORK/sh.snap" "$WORK/rs.snap" | head -c 500)"
fi
finish

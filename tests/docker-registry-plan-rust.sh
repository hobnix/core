#!/usr/bin/env bash
# hs sys docker-registry plan add|remove: the Rust operation (rust:docker-registry, hobnix_core::ops "docker-registry plan") and
# scripts/docker-registry-change.sh plan side by side, over the same state folder, the same vault folder and the same pretended Incus (HS_INCUS: its one `sh -c` answers with the file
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

compare() {   # compare <what> <command words after the program name...>: the same stdout and exit code; no token printed
  local what=$1; shift
  answer sh bash "$SCRIPTS/docker-registry-change.sh" "$@"
  answer rs "$bin" docker-registry "$@"
  same_answer "$what"
  if cat "$WORK/sh.out" "$WORK/sh.err" "$WORK/rs.out" "$WORK/rs.err" | grep -qF "$CANARY"; then fail "$what: a token was printed"; else pass "$what: no token printed"; fi
}
codes() { check_eq "$1: first lines" "$2" "$(head -n 3 "$WORK/rs.out" | tr '\n' '|') rc $(cat "$WORK/rs.rc")"; }
dockeron() { echo docker > "$WORK/capabilities"; mkdir -p "$WORK/etc"; }

echo "-- the plan of an add"
reset; up; dockeron; markers
compare "add, no login yet, no vault" plan add ghcr.io --user wolf
codes "add, no vault" "status	ok|heading	add registry ghcr.io|step	Test the login to ghcr.io| rc 0"
grep -q "Store the token$" "$WORK/rs.out" && pass "no vault: Store the token" || fail "no vault: Store the token"
printf 'ghcr.io\twolf\n' > "$HS_STATE_DIR/docker-registries.tsv"; token ghcr.io
compare "add, a login is there: replace" plan add ghcr.io --user wolf
grep -q "Replace the stored token of ghcr.io" "$WORK/rs.out" && pass "replace" || fail "replace"
echo uuid > "$HS_STATE_DIR/vault-uuid"; export HS_VAULT_OPEN=1
compare "add, vault open, a login is there" plan add ghcr.io --user wolf
compare "add, vault open, new host" plan add quay.io --user wolf
grep -q "Store the token in the vault" "$WORK/rs.out" && pass "vault: in the vault" || fail "vault: in the vault"
compare "add, a port, a repeated --user, --confirm ignored" plan add registry.example:5000 --user a --confirm x --user b.c@d+e-f
unset HS_VAULT_OPEN
compare "add, vault closed" plan add quay.io --user wolf
codes "add, vault closed" "status	refused|reason	The vault is closed: the token cannot be stored.|fix	hs vault open| rc 1"
grep -q "^fix	hs vault open$" "$WORK/rs.out" && pass "vault.locked has its fix" || fail "vault.locked has its fix"

echo "-- add refusals, in the order of the script"
rm -f "$HS_STATE_DIR/vault-uuid"
for h in Bad_Host -x .x "a b" ghcr.io: ghcr.io:123456 "$(printf 'a%.0s' $(seq 101))"; do compare "add, address '$h'" plan add "$h" --user wolf; done
compare "add, a 100 letter address" plan add "$(printf 'a%.0s' $(seq 100))" --user wolf
compare "add, port of five digits" plan add ghcr.io:65535 --user wolf
compare "add, no user" plan add ghcr.io
compare "add, bad user" plan add ghcr.io --user -wolf
compare "add, user of 100 and 101 letters" plan add ghcr.io --user "$(printf 'u%.0s' $(seq 100))"
compare "add, user of 101 letters" plan add ghcr.io --user "$(printf 'u%.0s' $(seq 101))"
rm -f "$WORK/capabilities"
compare "add, Docker off" plan add ghcr.io --user wolf
codes "Docker off" "status	refused|reason	Docker is not on or not running.|code	docker.off| rc 1"
dockeron; printf 'Stopped\n' > "$W/status"
compare "add, Docker stopped" plan add ghcr.io --user wolf
echo uuid > "$HS_STATE_DIR/vault-uuid"
compare "add, Docker stopped and the vault closed: Docker first" plan add ghcr.io --user wolf
compare "add, bad host and the vault closed" plan add Bad_Host --user wolf
rm -f "$HS_STATE_DIR/vault-uuid"; up

echo "-- the plan of a remove"
reset; up; dockeron
ps paperless running "" "ghcr.io/me/app:1" h1 web paperless-1 False
ps blog running "" "ghcr.io/me/blog" h3 web blog-1 False
markers
printf 'ghcr.io\twolf\nquay.io\tu\nnouser.io\n' > "$HS_STATE_DIR/docker-registries.tsv"; token ghcr.io; token quay.io
compare "remove, two apps use it" plan remove ghcr.io
grep -q "^warn	These apps use it and cannot pull new images afterwards: blog,paperless.$" "$WORK/rs.out" && pass "the warning names the apps" || fail "the warning names the apps"
grep -q "^confirm_name	ghcr.io$" "$WORK/rs.out" && pass "the typed name is the host" || fail "the typed name is the host"
compare "remove, no app uses it" plan remove quay.io
compare "remove, --confirm is ignored" plan remove quay.io --confirm quay.io
compare "remove, unknown" plan remove other.io
codes "remove, unknown" "status	refused|reason	No registry called 'other.io' is set up.|code	registry.unknown| rc 1"
compare "remove, a login without a user is not known" plan remove nouser.io
compare "remove, bad address" plan remove Bad_Host
echo uuid > "$HS_STATE_DIR/vault-uuid"
compare "remove, vault closed" plan remove ghcr.io
codes "remove, vault closed" "status	refused|reason	The vault is closed: the token for ghcr.io is in it.|fix	hs vault open| rc 1"
compare "remove, vault closed, unknown host: locked first" plan remove other.io
compare "remove, vault closed, bad address: invalid" plan remove Bad_Host
export HS_VAULT_OPEN=1
compare "remove, vault open" plan remove ghcr.io
unset HS_VAULT_OPEN; rm -f "$HS_STATE_DIR/vault-uuid"
printf 'Stopped\n' > "$W/status"
compare "remove, Docker stopped" plan remove ghcr.io
up
rm -f "$WORK/capabilities"
compare "remove, Docker off" plan remove ghcr.io
dockeron

echo "-- every other shape is the script's"
compare "no words" plan
compare "no host" plan add
compare "an unknown action" plan frobnicate ghcr.io
compare "--user without a value" plan add ghcr.io --user
compare "--confirm without a value" plan remove ghcr.io --confirm
compare "an unknown option" plan add ghcr.io --evil x
compare "a stray word" plan add ghcr.io x
compare "no verb words" ""

echo "-- nothing is written, no token is read"
before=$(find "$HS_STATE_DIR" "$HS_VAULT_DIR" -type f -exec cksum {} + | sort)
"$bin" docker-registry plan remove ghcr.io >/dev/null 2>&1 || true
"$bin" docker-registry plan add ghcr.io --user wolf >/dev/null 2>&1 || true
check_eq "the files are as they were" "$before" "$(find "$HS_STATE_DIR" "$HS_VAULT_DIR" -type f -exec cksum {} + | sort)"

echo "-- the rows"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker-registry plan add ghcr.io --user wolf
check_eq "the plan row runs hobnix docker-registry plan add ghcr.io --user wolf" "docker-registry plan add ghcr.io --user wolf" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
rm -f "$WORK/hobnix-words"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker-registry start add ghcr.io --user wolf
check_eq "the start row runs the program, which hands add to the script" "docker-registry start add ghcr.io --user wolf" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/docker-registry-change.sh" plan remove ghcr.io
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys docker-registry plan remove ghcr.io
  same_answer "hs sys docker-registry plan without the program runs docker-registry-change.sh"
fi
finish

#!/usr/bin/env bash
# hs sys release plan: the Rust operation (rust:release, hobnix_core::ops "release plan") and `release-change.sh plan` side by side, on real checkouts and
# signed tags made in the test. The contract of the row is stdout and the exit code: both must be the same, byte for byte. A refusal is answered by
# the script also through the program (it hands the call over), so those cases check that the hand-over happens.
# Not compared: the text on stderr; the run as the owner of the checkout (see tests/system-updates-rust.sh).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, off Linux or without git, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v git >/dev/null 2>&1 || { echo "  skip  needs git"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_REPO HS_SETTINGS_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_SCRIPTS=$root/scripts
mkdir -p "$HS_STATE_DIR/settings" "$HS_ETC_DIR"
G="git -c user.name=t -c user.email=t@t -c commit.gpgsign=false -c tag.gpgsign=false"

answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then "$BASH" "$root/scripts/release-change.sh" "$@" 2>/dev/null </dev/null; else "$bin" release "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash plan channel "${@:2}")" "$(answer rust plan channel "${@:2}")"; }
all() { for n in stable beta edge; do same "$1: from ${2:-stable} to $n" "$n"; done; }
channel() { printf '%s\n' "$1" > "$HS_STATE_DIR/settings/updateChannel"; }

R=$WORK/repo; mkdir -p "$R"; export HS_REPO=$R; channel stable
echo "-- not a checkout"
same "git cannot list the tags" beta
git -C "$R" init -q -b main; echo 0 > "$R/f"; git -C "$R" add f; $G -C "$R" commit -q -m zero
echo "-- no tags"
all "no tags"
echo "-- tags that are not signed"
git -C "$R" update-ref refs/remotes/origin/develop HEAD
$G -C "$R" tag -a v1.0.0 -m x
all "an unsigned tag without a signers file"
echo "-- words"
words() {   # words <the words as one line>: the same answer from both
  local args
  read -ra args <<<"$1"
  check_eq "words: $1" "$(answer bash "${args[@]}")" "$(answer rust "${args[@]}")"
}
words "plan channel nightly"
words "plan channel stable"
words "plan other beta"
words "plan channel beta --confirm"
words "plan channel beta --force x"
words "plan channel"
words "plan"
words "plan channel beta --confirm beta"

echo "-- signed tags"
if ! command -v ssh-keygen >/dev/null 2>&1; then skip "ssh-keygen is missing: the signature cases"; finish; exit $?; fi
ssh-keygen -q -t ed25519 -N '' -f "$WORK/key" -C t >/dev/null
mkdir -p "$R/config/trusted-keys"
printf 'rel namespaces="git" %s\n' "$(cut -d' ' -f1,2 "$WORK/key.pub")" > "$R/config/trusted-keys/server.allowed_signers"
mkdir -p "$HS_ETC_DIR/trusted-keys"; cp "$R/config/trusted-keys/server.allowed_signers" "$HS_ETC_DIR/trusted-keys/"   # the copy that counts
SIGN="-c gpg.format=ssh -c user.signingkey=$WORK/key.pub -c user.name=t -c user.email=t@t"
git -C "$R" tag -d v1.0.0 >/dev/null
git -C "$R" $SIGN tag -s v1.0.0 -m rel 2>/dev/null
if ! git -C "$R" cat-file -p v1.0.0 2>/dev/null | grep -q 'BEGIN SSH SIGNATURE'; then skip "this ssh-keygen/git cannot sign tags here"; finish; exit $?; fi
all "HEAD on the signed release"
channel beta; all "HEAD on the signed release" beta
channel edge; all "HEAD on the signed release" edge
channel stable
git -C "$R" checkout -q -b ahead; echo 1 > "$R/f"; git -C "$R" add f; $G -C "$R" commit -q -m one
all "HEAD ahead of the release"
git -C "$R" $SIGN tag -s v1.1.0-beta.1 -m b 2>/dev/null
git -C "$R" checkout -q v1.0.0 2>/dev/null
all "a newer signed beta"
git -C "$R" update-ref -d refs/remotes/origin/develop
same "edge without origin/develop" edge
channel edge
same "from edge down to stable" stable
channel stable
git -C "$R" update-ref refs/tags/v1.9.0 "$(git -C "$R" rev-parse v1.0.0)"
same "a signed object under a newer name" beta
check_eq "and it is refused with its code" "code	release.signature-invalid" "$(answer rust plan channel beta | grep '^code')"
finish

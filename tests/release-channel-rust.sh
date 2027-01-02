#!/usr/bin/env bash
# hs sys release show: the Rust operation (rust:release, hobnix_core::ops "release show", the Git adapter of ADR 0047) and `release-channel.sh --show`
# side by side, on real checkouts and signed tags made in the test. The contract of the row is stdout and the exit code: both must be the same,
# byte for byte.
# Not compared:
#   - the two lines the script prints before it ends with exit code 1 when Git cannot list tags (no checkout, no git): the program has none;
#   - the run as the owner of the checkout (see tests/system-updates-rust.sh);
#   - the text on stderr of a refusal (the program puts "hobnix: " before its sentence);
#   - tags whose numbers are equal but written with other zeros (v01.2.3 and v1.2.3): the script falls back to the locale of `sort`, the program to
#     the bytes of the line. The signed-tag cases are skipped when this ssh-keygen or git cannot sign tags.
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
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc
mkdir -p "$HS_STATE_DIR/settings" "$HS_ETC_DIR"
G="git -c user.name=t -c user.email=t@t -c commit.gpgsign=false -c tag.gpgsign=false"

answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then "$BASH" "$root/scripts/release-channel.sh" "${@:---show}" 2>/dev/null </dev/null; else "$bin" release "${@:-show}" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash --show)" "$(answer rust show)"; }
# only the exit code: when Git cannot list tags the script prints `channel` and `installed` and ends with exit code 1 (a read in the core comes as one,
# so its failure has no lines): the code is the contract of such a call
same_code() { check_eq "$1: exit code" "$(answer bash --show | tail -n 1)" "$(answer rust show | tail -n 1)"; }
channel() { if [ -n "$1" ]; then printf '%s\n' "$1" > "$HS_STATE_DIR/settings/updateChannel"; else rm -f "$HS_STATE_DIR/settings/updateChannel"; fi; }

echo "-- no checkout, no tags"
export HS_REPO=$WORK/none; channel ""
same_code "a folder that does not exist"
R=$WORK/repo; mkdir -p "$R"; export HS_REPO=$R
same_code "a folder without .git"
git -C "$R" init -q -b main; echo 0 > "$R/f"; git -C "$R" add f; $G -C "$R" commit -q -m zero
same "no tags: every channel offers nothing but edge"
for c in stable beta edge nightly ""; do channel "$c"; same "channel '$c' without tags"; done
channel ""

echo "-- tags, one channel after the other"
git -C "$R" update-ref refs/remotes/origin/develop HEAD
$G -C "$R" tag -a v0.9.0 -m x
echo 1 > "$R/f"; git -C "$R" add f; $G -C "$R" commit -q -m one
$G -C "$R" tag -a v1.0.0-beta.1 -m x
$G -C "$R" tag -a v1.0.0-beta.2 -m x
$G -C "$R" tag -a v1.0.0-beta.10 -m x
echo 2 > "$R/f"; git -C "$R" add f; $G -C "$R" commit -q -m two
$G -C "$R" tag -a v1.0.0 -m x
$G -C "$R" tag -a v1.1.0-beta.1 -m x
$G -C "$R" tag -a v1.0.0-rc.1 -m x
$G -C "$R" tag -a vfoo -m x
$G -C "$R" tag -a v1.2 -m x
$G -C "$R" tag -a v1.10.0 -m x
git -C "$R" update-ref -d refs/tags/v1.10.0
for c in stable beta edge nightly ""; do channel "$c"; same "channel '$c': a release above its betas"; done
git -C "$R" checkout -q v1.0.0 2>/dev/null
for c in stable beta edge; do channel "$c"; same "channel '$c' with HEAD on the release"; done
git -C "$R" checkout -q v0.9.0 2>/dev/null
for c in stable beta edge; do channel "$c"; same "channel '$c' with HEAD behind every target"; done
git -C "$R" checkout -q main 2>/dev/null
echo 3 > "$R/f"; git -C "$R" add f; $G -C "$R" commit -q -m three
for c in stable beta edge; do channel "$c"; same "channel '$c' with HEAD ahead of the tags"; done
git -C "$R" checkout -q -b side v0.9.0 2>/dev/null; echo 4 > "$R/f"; git -C "$R" add f; $G -C "$R" commit -q -m side
for c in stable beta edge; do channel "$c"; same "channel '$c' on a branch that left the tags"; done
git -C "$R" checkout -q main
git -C "$R" update-ref -d refs/remotes/origin/develop
channel edge; same "edge without origin/develop: unknown"
channel stable
git -C "$R" tag -d v1.0.0 >/dev/null; git -C "$R" tag -d v1.1.0-beta.1 >/dev/null
same "the stable channel falls back to the betas' absence"
$G -C "$R" tag -a v1.0.0 -m y
printf '%s\r\n' "ignored" > /dev/null

echo "-- no git program"
mkdir -p "$WORK/bin"
for tool in stat id dirname cat sed tr awk sort tail head grep cut mkdir date; do ln -sf "$(command -v $tool)" "$WORK/bin/$tool" 2>/dev/null || true; done
check_eq "git is not installed: exit code" "$(PATH=$WORK/bin answer bash --show | tail -n 1)" "$(PATH=$WORK/bin answer rust show | tail -n 1)"

echo "-- the words of the call"
check_eq "extra words are ignored" "$(answer bash --show extra)" "$(answer rust show extra)"
check_eq "no word is a usage error" "1" "$("$bin" release >/dev/null 2>&1; echo $?)"
check_eq "another word is a usage error" "1" "$("$bin" release bogus >/dev/null 2>&1; echo $?)"

echo "-- signed tags"
if ! command -v ssh-keygen >/dev/null 2>&1; then skip "ssh-keygen is missing: the signature cases"; finish; exit $?; fi
ssh-keygen -q -t ed25519 -N '' -f "$WORK/key" -C t >/dev/null
ssh-keygen -q -t ed25519 -N '' -f "$WORK/other" -C o >/dev/null
S=$WORK/signed; git init -q -b main "$S"; echo 0 > "$S/f"; git -C "$S" add f; $G -C "$S" commit -q -m zero
export HS_REPO=$S; channel stable
git -C "$S" update-ref refs/remotes/origin/develop HEAD
$G -C "$S" tag -a v1.0.0 -m unsigned
same "an unsigned tag without a signers file"
mkdir -p "$S/config/trusted-keys"
COPY=$HS_ETC_DIR/trusted-keys/server.allowed_signers; mkdir -p "$HS_ETC_DIR/trusted-keys"   # the copy that counts
printf '# a comment\n\n   \n' > "$COPY"
same "a signers file with comments only"
printf 'rel namespaces="git" %s\n' "$(cut -d' ' -f1,2 "$WORK/key.pub")" > "$COPY"
same "an unsigned tag with a signers file"
SIGN="-c gpg.format=ssh -c user.signingkey=$WORK/key.pub -c user.name=t -c user.email=t@t"
git -C "$S" $SIGN tag -s v1.1.0 -m rel 2>/dev/null
if ! git -C "$S" cat-file -p v1.1.0 2>/dev/null | grep -q 'BEGIN SSH SIGNATURE'; then skip "this ssh-keygen/git cannot sign tags here"; finish; exit $?; fi
same "a tag signed with the trusted key (the newest release)"
check_eq "and it is signed" "signed	yes" "$(answer rust show | grep '^signed')"
git -C "$S" -c gpg.format=ssh -c user.signingkey="$WORK/other.pub" -c user.name=t -c user.email=t@t tag -s v1.2.0 -m x 2>/dev/null
same "a tag signed with another key"
git -C "$S" update-ref refs/tags/v1.9.0 "$(git -C "$S" rev-parse v1.1.0)"
same "the same signed object under a newer name"
check_eq "and it is not accepted" "signed	no" "$(answer rust show | grep '^signed')"
git -C "$S" $SIGN tag -s v1.10.0-beta.1 -m b 2>/dev/null
channel beta; same "a signed beta"
channel edge; same "the edge channel is a branch: no signature"
channel stable

finish

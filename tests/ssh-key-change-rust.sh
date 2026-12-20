#!/usr/bin/env bash
# hs sys ssh-key plan|start: the Rust operations (rust:ssh-key, hobnix_core::ops "ssh-key add" and "ssh-key remove") and
# ssh-key-change.sh side by side, each on its own copy of the same machine.toml with real ssh-keygen keys. The contract of the rows is
# stdout and the exit code, and what start leaves behind: the machine.toml and the copy machine.toml.before-ssh-key must be the same,
# byte for byte. start of the program is an inline change (ADR 0046 C5): no job, the answer is `status done` as the script's is.
# Not compared, because the row does not promise it:
#   - the text on stderr (the program says `hobnix: ...` where the script says nothing).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, off Linux or without ssh-keygen, python3 or flock the test
# is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
for tool in ssh-keygen python3 flock; do command -v "$tool" >/dev/null 2>&1 || { echo "  skip  needs $tool"; exit 77; }; done
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_LOG HS_CALLER HS_UNIT HS_SSH_CURRENT_FP SSH_CONNECTION HS_REQUEST_ID HS_GUIDED_TTY
export HS_LANG=en HS_PLAIN=1 HS_PROC_ROOT=$WORK/noproc HS_ADMIN_USER_FILE=$WORK/admin-user

for n in a b c; do ssh-keygen -q -t ed25519 -N '' -C "key-$n@pc" -f "$WORK/$n" >/dev/null; done
ssh-keygen -q -t rsa -b 2048 -N '' -C "old rsa key" -f "$WORK/r" >/dev/null
keyline() { cat "$WORK/$1.pub"; }
fp() { ssh-keygen -lf "$WORK/$1.pub" | awk '{ print $2 }'; }

# a side is a copy of the machine file and a state folder of its own, and a job folder and lock folder
for side in sh rs; do
  mkdir -p "$WORK/$side/state" "$WORK/$side/jobs" "$WORK/$side/locks"
  {
    echo "export HS_MACHINE_FILE=$WORK/$side/machine.toml HS_STATE_DIR=$WORK/$side/state HS_JOBS_DIR=$WORK/$side/jobs HS_ILOCK_DIR=$WORK/$side/locks"
    echo "export HS_LOCK=$WORK/$side/bulk.lock HS_LOCK_ADMIN=$WORK/$side/bulk.admin HS_PROC_ROOT=$WORK/noproc HS_ADMIN_USER_FILE=$WORK/admin-user"
  } > "$WORK/$side/env"
done
echo "adminuser" > "$WORK/admin-user"

reset_sides() {   # reset_sides <machine.toml on stdin>: the same file on both sides, nothing kept from before
  local text; text=$(cat)
  for side in sh rs; do
    printf '%s\n' "$text" > "${WORK:?}/${side:?}/machine.toml"
    rm -f "${WORK:?}/${side:?}/state/machine.toml.before-ssh-key" "${WORK:?}/${side:?}/state/last-rebuild-seconds"
  done
}
answer() {   # answer <side> <command...>
  local side=$1 rc=0; shift
  echo "$WORK/$side" > "$WORK/side"
  # shellcheck disable=SC1090
  ( . "$WORK/$side/env"; timeout 60 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" ) || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
both() {   # both <what> <verb> <action> <argument...>: the same words to the script and the program
  local what=$1; shift
  answer sh bash "$SCRIPTS/ssh-key-change.sh" "$@"
  answer rs "$bin" ssh-key "$@"
  # the two sides keep their files in folders of their own: the path in a text is the only difference allowed
  sed -i "s#$WORK/sh/#$WORK/SIDE/#g" "$WORK/sh.out"; sed -i "s#$WORK/rs/#$WORK/SIDE/#g" "$WORK/rs.out"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}
same_files() {   # same_files <what>: what start left behind
  if cmp -s "$WORK/sh/machine.toml" "$WORK/rs/machine.toml"; then pass "same file: $1"
  else fail "files differ: $1: $(cat -A "$WORK/sh/machine.toml" | head -c 500) | $(cat -A "$WORK/rs/machine.toml" | head -c 500)"; fi
  local copy=machine.toml.before-ssh-key
  if [ ! -e "$WORK/sh/state/$copy" ] && [ ! -e "$WORK/rs/state/$copy" ]; then pass "no copy of the old file on either side: $1"
  elif cmp -s "$WORK/sh/state/$copy" "$WORK/rs/state/$copy" 2>/dev/null; then pass "same copy of the old file: $1"
  else fail "the copy of the old file differs or is missing: $1"; fi
}

two_keys() {
  cat <<EOF2
hostName = "homeserver"
# the keys that may log in
sshKeys = [
  "$(keyline a)",
  "$(keyline b)",
]
nic = "enp3s0"
EOF2
}

echo "-- plan"
two_keys | reset_sides
both "plan: add" plan add "$(keyline c)"
both "plan: add a comment of several words" plan add "$(keyline r)"
both "plan: a listed key" plan add "$(keyline a)"
both "plan: not a key" plan add "hello world"
both "plan: a private key" plan add "-----BEGIN OPENSSH ""PRIVATE KEY-----"
both "plan: options in front" plan add 'command="rm -rf /" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA x'
both "plan: a broken body" plan add "ssh-ed25519 AAAAAAAAAAAAAAAAAAAAAAAA me@pc"
both "plan: a quote in the comment" plan add "$(keyline c | tr -d '\n') \"x"
both "plan: a dollar in the comment" plan add "$(keyline c | tr -d '\n') \$(id)"
both "plan: two lines" plan add "$(keyline c)
$(keyline b)"
both "plan: too long" plan add "ssh-ed25519 $(head -c 900 /dev/zero | tr '\0' A)"
both "plan: no key" plan add
both "plan: unknown option" plan add "$(keyline c)" --evil
both "plan: unknown action" plan wipe x
both "plan: remove" plan remove "$(fp b)"
both "plan: remove, an id that is no key" plan remove "SHA256:nope"
both "plan: remove, the session key" env HS_SSH_CURRENT_FP="$(fp b)" plan remove "$(fp b)"
echo "bob" > "$WORK/admin-user"
both "plan: remove, the admin has another name" plan remove "$(fp b)"
echo "adminuser" > "$WORK/admin-user"
for side in sh rs; do echo 305 > "$WORK/$side/state/last-rebuild-seconds"; done
both "plan: the last rebuild took 6 minutes" plan add "$(keyline c)"
for side in sh rs; do echo "soon" > "$WORK/$side/state/last-rebuild-seconds"; done
both "plan: a time that is no number" plan add "$(keyline c)"
printf 'hostName = "h"\nsshKeys = [ "%s" ]\n' "$(keyline a)" | reset_sides
both "plan: the last key" plan remove "$(fp a)"

echo "-- start: add"
two_keys | reset_sides
both "start: adds a key" start add "$(keyline c)"
same_files "adds a key"
check_eq "three keys in the file of the program" "3" "$(grep -c '"ssh-' "$WORK/rs/machine.toml")"
check_eq "the program left the rest of the file as it was" 'nic = "enp3s0"' "$(tail -n1 "$WORK/rs/machine.toml")"
check_out "the comment above the list stays" "^# the keys that may log in" cat "$WORK/rs/machine.toml"
both "start: the same key again" start add "$(keyline c)"
same_files "the same key again"
both "start: a bad key writes nothing" start add "nonsense"
same_files "a bad key"
both "start: an rsa key with a comment of several words" start add "$(keyline r)"
same_files "an rsa key"

echo "-- start: other layouts of the file"
printf 'sshKeys = [ "%s", "%s" ]\nx = 1\n' "$(keyline a)" "$(keyline b)" | reset_sides
both "start: add to a list on one line" start add "$(keyline c)"
same_files "a list on one line"
printf 'hostName = "h"\n# sshKeys = ["ssh-rsa old"]\nnic = "x"\n' | reset_sides
both "start: add to a list that is commented out" start add "$(keyline c)"
same_files "a commented list"
printf 'hostName = "h"\nsshKeys = [] # nobody yet\n' | reset_sides
both "start: add to an empty list" start add "$(keyline c)"
same_files "an empty list"

echo "-- start: remove"
two_keys | reset_sides
both "start: without the word" start remove "$(fp b)"
both "start: a wrong word" start remove "$(fp b)" --confirm yes
check_eq "nothing was removed" "2" "$(grep -c '"ssh-' "$WORK/rs/machine.toml")"
both "start: the session key" env HS_SSH_CURRENT_FP="$(fp b)" start remove "$(fp b)" --confirm remove
check_eq "and is still there" "2" "$(grep -c '"ssh-' "$WORK/rs/machine.toml")"
both "start: with the word" start remove "$(fp b)" --confirm remove
same_files "a removal"
check_eq "one key is left in the file of the program" "1" "$(grep -c '"ssh-' "$WORK/rs/machine.toml")"
both "start: the last key" start remove "$(fp a)" --confirm remove
check_eq "the last key is still there" "1" "$(grep -c '"ssh-' "$WORK/rs/machine.toml")"
both "start: an unknown id" start remove "SHA256:nope" --confirm remove

echo "-- the lock of machine.toml"
# a core change holds the lock while it writes: a second one is refused with the words of the lock, and nothing is written
two_keys | reset_sides
mkdir -p "$WORK/rs/locks"
( exec 9>>"$WORK/rs/locks/machine.toml"; flock 9; sleep 15 ) &
holder=$!
sleep 0.5
answer rs "$bin" ssh-key start add "$(keyline c)"
check_eq "a held lock refuses the change" "1" "$(cat "$WORK/rs.rc")"
check_out "and says so" "machine.toml is being changed" cat "$WORK/rs.out"
check_eq "nothing was written" "2" "$(grep -c '"ssh-' "$WORK/rs/machine.toml")"
kill "$holder" 2>/dev/null; wait "$holder" 2>/dev/null
finish

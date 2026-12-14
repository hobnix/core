#!/usr/bin/env bash
# hs sys ssh-key list: the Rust operation (rust:ssh-key, hobnix_core::ops "ssh-key list") and ssh-key.sh --list side by side, on the
# same copy of machine.toml. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared, because the row does not promise it:
#   - the text of the refusal when the file or the list is missing (the shell writes it on stdout and names the path, the program
#     writes it on stderr and says machine.toml): only the exit code is compared there;
#   - a key line that holds a tab (the shell would write it into the columns, as it is) and a line of the list that is not a text.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, off Linux or without ssh-keygen
# and python3 (machine.toml is read with tomllib by the shell), the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v ssh-keygen >/dev/null 2>&1 || { echo "  skip  needs ssh-keygen"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_SSH_CURRENT_FP SSH_CONNECTION
export HS_LANG=en HS_PLAIN=1 HS_STATE_DIR=$WORK/state HS_MACHINE_FILE=$WORK/machine.toml HS_PROC_ROOT=$WORK/noproc

for n in a b c; do ssh-keygen -q -t ed25519 -N '' -C "key-$n@pc" -f "$WORK/$n" >/dev/null; done
ssh-keygen -q -t rsa -b 2048 -N '' -C "old rsa key" -f "$WORK/r" >/dev/null
ssh-keygen -q -t ecdsa -b 256 -N '' -f "$WORK/e" >/dev/null   # a key without a comment of its own
ssh-keygen -q -t ed25519 -N '' -C "" -f "$WORK/n" >/dev/null  # an empty comment
keyline() { cat "$WORK/$1.pub"; }
fp() { ssh-keygen -lf "$WORK/$1.pub" | awk '{ print $2 }'; }

answer() {   # answer <side> <command...>: stdout, stderr and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {   # same_answer <what> [rc-only]: the shell side and the Rust side
  if { [ "${2:-}" = rc-only ] || cmp -s "$WORK/sh.out" "$WORK/rs.out"; } && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 600) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 600) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <lines> [env...]: the machine.toml on stdin; both give this many lines
  local what=$1 lines=$2; shift 2
  cat > "$HS_MACHINE_FILE"
  answer sh env "$@" bash "$SCRIPTS/ssh-key.sh" --list
  answer rs env "$@" "$bin" ssh-key --list
  same_answer "$what"
  check_eq "$what: lines and exit code" "$lines 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}

echo "-- shell and Rust give the same lines"
compare "no key" 0 <<EOF2
hostName = "h"
sshKeys = []
EOF2
compare "keys of several types and comments" 4 <<EOF2
hostName = "homeserver"
sshKeys = [
  "$(keyline a)",
  "$(keyline r)",
  "$(keyline e)",
  "$(keyline n)",
]
nic = "enp3s0"
EOF2
compare "the key of the session is marked" 2 HS_SSH_CURRENT_FP="$(fp b)" <<EOF2
sshKeys = [ "$(keyline a)", "$(keyline b)" ]
EOF2
compare "a session key that is none of them" 2 HS_SSH_CURRENT_FP="SHA256:nothing" <<EOF2
sshKeys = [ "$(keyline a)", "$(keyline b)" ]
EOF2
compare "an empty line is skipped" 1 <<EOF2
sshKeys = [ "", "$(keyline c)" ]
EOF2
compare "a line ssh-keygen does not accept: the comment is the id" 2 HS_SSH_CURRENT_FP="me@pc" <<EOF2
sshKeys = [ "ssh-ed25519 AAAAnotreallyakey me@pc", "garbage" ]
EOF2
compare "the file in another layout (comments, a table after the list)" 2 <<EOF2
# sshKeys = ["ssh-rsa old"]
sshKeys = ["$(keyline a)",   # a trailing comment
  '$(keyline b)']
[net]
x = 1
EOF2

echo "-- a file without the list, and without a file"
printf 'hostName = "h"\n' > "$HS_MACHINE_FILE"
answer sh bash "$SCRIPTS/ssh-key.sh" --list
answer rs "$bin" ssh-key --list
same_answer "no list: the same exit code" rc-only
check_eq "no list: exit code 1" "1" "$(cat "$WORK/rs.rc")"
rm -f "$HS_MACHINE_FILE"
answer sh bash "$SCRIPTS/ssh-key.sh" --list
answer rs "$bin" ssh-key --list
same_answer "no file: the same exit code" rc-only

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys ssh-key list
check_eq "the row runs hobnix ssh-key --list" "ssh-key --list" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  printf 'sshKeys = [ "%s" ]\n' "$(keyline a)" > "$HS_MACHINE_FILE"
  answer sh bash "$SCRIPTS/ssh-key.sh" --list
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys ssh-key list
  same_answer "hs sys ssh-key list without the program runs ssh-key.sh"
fi
finish

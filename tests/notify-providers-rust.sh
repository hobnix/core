#!/usr/bin/env bash
# hs sys notify providers: the Rust operation (rust:notify, hobnix_core::ops "notify providers") and scripts/notify-channel.sh --providers side by
# side, over the real providers of scripts/notify and over fake ones. The contract of the row is stdout and the exit code: both must be the same,
# byte for byte.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the order of providers and keys when the locale sorts differently from the bytes (the test runs with LC_ALL=C);
#   - a setting key that is a shell pattern (the script expands `*` in it);
#   - a provider that runs longer than 20 seconds (the program stops it; the script waits);
#   - what a provider writes to the error output (the script shows it, the program drops it);
#   - a caller that cannot read the channel folder (the script asks sudo; the providers need no channel).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_PROVIDERS HS_NOTIFY_CHANNELS_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_STATE_DIR=$WORK/state HS_NOTIFY_NO_SUDO=1 HS_SCRIPTS=$SCRIPTS
mkdir -p "$WORK/state" "$WORK/prov"

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 30 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 800) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 800) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <lines>
  answer sh bash "$SCRIPTS/notify-channel.sh" --providers
  answer rs "$bin" notify --providers
  same_answer "$1"
  check_eq "$1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
provider() {   # provider <name> <body>: a fake provider script
  printf '#!/usr/bin/env bash\n%s\n' "$2" > "$WORK/prov/$1.sh"
}

echo "-- the real providers"
unset HS_NOTIFY_PROVIDERS
compare "ntfy, email and matrix of scripts/notify" 9

echo "-- fake providers"
export HS_NOTIFY_PROVIDERS=$WORK/prov
rm -f "$WORK"/prov/*
compare "no provider" 0
provider zeta 'case "$1" in fields) printf "b\tLabel b\ttext\trequired\t^x$\na\tLabel a\tsecret\toptional\t-\n" ;; caps) echo "alarm status" ;; esac'
provider alpha 'case "$1" in fields) printf "token\tToken\tsecret\trequired\t\n" ;; esac'
compare "two providers in the order of the names, keys sorted, no caps is the default" 3
rm -f "$WORK"/prov/*.sh
provider alpha 'case "$1" in fields) printf "k\tL\tt\tr\tp\nk\tL2\tt2\tr2\tp2\n" ;; caps) echo "alarm"; exit 3 ;; esac'
compare "a key twice keeps the last, a failing caps is the default even when it printed" 1
rm -f "$WORK"/prov/*.sh
provider alpha 'case "$1" in fields) printf "\tk\t\tLabel\ttext\trequired\tpat\t\t\n\n" ;; caps) printf "status  heartbeat\n\n" ;; esac'
compare "tabs in front and runs of tabs collapse, spaces in caps become commas" 1
rm -f "$WORK"/prov/*.sh
provider alpha 'case "$1" in fields) printf "k\tL\tt\tr\tp\tmore\ttabs\there\n" ;; esac'
compare "more fields than names: the last one gets the rest" 1
rm -f "$WORK"/prov/*.sh
provider alpha 'case "$1" in fields) printf "k\tL\n" ;; esac'
compare "fewer fields than names: empty, not a dash (only the pattern has one)" 1
rm -f "$WORK"/prov/*.sh
provider alpha 'case "$1" in fields) printf "k\tL\tt\tr\tp" ;; esac'
compare "a last line without a newline is not read" 0
rm -f "$WORK"/prov/*.sh
provider alpha 'case "$1" in fields) printf "k\tL\tt\tr\tp\n"; exit 5 ;; esac'
compare "fields that exit with an error are read all the same" 1
rm -f "$WORK"/prov/*.sh
provider alpha 'echo "fails to start" >&2; exit 9'
compare "a provider that prints nothing" 0
rm -f "$WORK"/prov/*.sh
provider alpha 'case "$1" in fields) printf "k\tL\tt\tr\tp\n" ;; caps) echo ;; esac'
compare "caps that print an empty line are the default" 1
provider Bad 'case "$1" in fields) printf "k\tL\tt\tr\tp\n" ;; esac'
provider "9nine" 'case "$1" in fields) printf "k\tL\tt\tr\tp\n" ;; esac'
provider good-name2 'case "$1" in fields) printf "k\tL\tt\tr\tp\n" ;; esac'
provider under_score 'case "$1" in fields) printf "k\tL\tt\tr\tp\n" ;; esac'
printf 'x' > "$WORK/prov/notascript.txt"; mkdir -p "$WORK/prov/adir.sh"; ln -sf "$WORK/prov/good-name2.sh" "$WORK/prov/linked.sh"; ln -sf "$WORK/prov/nowhere.sh" "$WORK/prov/dangling.sh"
compare "only [a-z][a-z0-9-]* files count: no upper case, digit first, underscore, folder, dangling link; a link to a file does" 3
rm -f "$WORK"/prov/*.sh "$WORK/prov/notascript.txt"; rm -rf "$WORK/prov/adir.sh"
echo "-- a folder that is not there"
export HS_NOTIFY_PROVIDERS=$WORK/none
compare "no provider folder" 0

echo "-- through the dispatcher"
unset HS_NOTIFY_PROVIDERS
answer sh bash "$SCRIPTS/notify-channel.sh" --providers
for caller in web ui timer test; do
  answer rs env HOBNIX_BIN="$bin" HS_CALLER="$caller" bash "$SCRIPTS/lib/hs.sh" sys notify providers
  same_answer "hs sys notify providers with the program (HS_CALLER=$caller)"
done
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys notify providers
check_eq "the row runs hobnix notify --providers" "notify --providers" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer fallback env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys notify providers
  cp "$WORK/fallback.out" "$WORK/rs.out"; cp "$WORK/fallback.rc" "$WORK/rs.rc"
  same_answer "hs sys notify providers without the program runs notify-channel.sh"
fi
finish

#!/usr/bin/env bash
# hs sys recipes asks <recipe> [<container>]: the Rust operation (rust:recipes, hobnix_core::ops "recipes asks") and recipe-asks.sh side by
# side, on the same recipe headers, answers files and instances. The contract of the row is stdout and the exit code: both must be the same,
# byte for byte. The Docker state, which the question where the app runs asks, comes from `hs sys docker status` in both: the script gets it
# through its test knob HS_DOCKER_STATUS, the program from its own read (the instance docker with its owner, and the capability on), and
# each case sets both to the same truth.
# Not compared, because the row does not promise it:
#   - the text on stderr of a refusal (the program puts "hobnix: " before its sentence);
#   - the script's `incus info` asks the client on the PATH, the program asks HS_INCUS or the one on the PATH (here the same fake);
#   - a header with a line that is not UTF-8 (the program reads it with replacement characters).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_REGISTRY HS_INCUS HS_DOCKER_STATUS
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_RECIPES_DIR=$WORK/recipes HS_STATE_DIR=$WORK/state HS_CAPABILITIES_FILE=$WORK/caps
mkdir -p "$HS_RECIPES_DIR" "$HS_STATE_DIR" "$WORK/bin"
: > "$WORK/instances"; : > "$HS_CAPABILITIES_FILE"

# one line per instance: `name` or `name:owner`
fake_incus "$WORK/bin/incus" <<FAKE
names="$WORK/instances"
case "\$1" in
  info) grep -qE "^\$2(:|\$)" "\$names" ;;
  list)
    printf '['; sep=
    while IFS=: read -r n o; do
      cfg='{}'; [ -z "\$o" ] || cfg="{\"user.hs.managed_by\":\"\$o\"}"
      printf '%s{"name":"%s","type":"container","status":"Running","config":%s,"expanded_devices":{}}' "\$sep" "\$n" "\$cfg"; sep=,
    done < "\$names"
    printf ']\n' ;;
  *) exit 3 ;;
esac
FAKE
export PATH=$WORK/bin:$PATH

recipe() {   # recipe <name> <run.sh text, printf %b>
  mkdir -p "$HS_RECIPES_DIR/$1"; printf '%b' "$2" > "$HS_RECIPES_DIR/$1/run.sh"
}
docker_state() {   # docker_state on|off [other instances...]: the same truth for the script and the program
  local state=$1; shift
  printf 'state\t%s\ninstance\tdocker\n' "$state" > "$WORK/dstat"
  export HS_DOCKER_STATUS="cat $WORK/dstat"
  if [ "$state" = on ]; then echo docker > "$HS_CAPABILITIES_FILE"; printf 'docker:docker\n' > "$WORK/instances"
  else : > "$HS_CAPABILITIES_FILE"; : > "$WORK/instances"; fi
  [ "$#" -eq 0 ] || printf '%s\n' "$@" >> "$WORK/instances"
}
same() {   # same <what> <args of the row...>
  local what=$1 a b; shift
  a=$(bash "$root/scripts/recipe-asks.sh" "$@" 2>/dev/null </dev/null; echo "rc=$?")
  b=$("$bin" recipes asks "$@" 2>/dev/null </dev/null; echo "rc=$?")
  check_eq "$what" "$a" "$b"
  [ "$a" = "$b" ] || { printf '%s\n--\n%s\n' "$a" "$b" | head -20; }
}

echo "-- the questions"
docker_state off
recipe none 'echo hi\n'
recipe fields '# ask: A|Label|text|dflt|^x$|B=1\n# ask: B|b|secret\n# ask: C|c|choice:a,b||\n# ask: D|d\n# ask: E\n# ask: F|f|text|1|2|3|4|5\n# ask: |empty key|text\n# input: form\n'
recipe crlf '# ask: A|a|text|||\r\n# input: terminal\r\n'
recipe emptyinput '# input: \n'
recipe twoinputs '# input: form\n# input: terminal\n'
for r in none fields crlf emptyinput twoinputs; do same "recipe $r" "$r"; done

echo "-- where it runs"
recipe lxc-only '# runs: lxc\n# ask: A|a|text\n'
recipe dock '# runs: lxc docker\n'
recipe dockfirst '# runs: docker lxc\n'
recipe dockvm '# runs: docker vm\n'
recipe vmonly '# runs: vm\n'
recipe many '# runs: lxc docker vm docker bad lxc\n'
recipe bad '# runs: nonsense\n'
recipe spaced '# runs:   vm   lxc\n'
recipe lines '# runs: vm\n# runs: lxc docker\n'
for state in off on; do
  docker_state "$state"
  for r in lxc-only dock dockfirst dockvm vmonly many bad spaced lines; do same "docker $state: $r" "$r"; done
done
echo "-- an instance, the saved runtime and a container name"
docker_state off dock
same "an instance of the recipe is there" dock
docker_state off
printf 'A=1\nRUNS=docker\n' > "$HS_STATE_DIR/recipe-dock.conf"
same "saved docker, Docker off" dock
same "saved docker, docker first" dockfirst
printf 'RUNS=lxc\nRUNS=docker\n' > "$HS_STATE_DIR/recipe-dock.conf"
same "the last RUNS counts" dock
printf 'RUNS=lxc\n' > "$HS_STATE_DIR/recipe-dock.conf"
same "saved lxc" dock
printf 'RUNS=docker\r\n' > "$HS_STATE_DIR/recipe-dock.conf"
same "saved docker with a carriage return" dock
rm -f "$HS_STATE_DIR/recipe-dock.conf"
printf 'RUNS=docker\n' > "$HS_STATE_DIR/recipe-other.conf"
same "the container name picks the file" dock other
same "an empty container name" dock ""
docker_state off other
same "the container name picks the instance" dock other

echo "-- refusals"
same "no such recipe" nothing
same "bad name" Bad
same "no name"
same "bad container" dock Bad
check_eq "a third word is refused" 1 "$("$bin" recipes asks dock web x >/dev/null 2>&1; echo $?)"
finish

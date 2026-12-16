#!/usr/bin/env bash
# hs sys parts plan|start enable|disable <part>: the Rust operation (rust:parts, hobnix_core::ops "parts switch", an inline change of ADR 0046 C5)
# and `part-change.sh` side by side, on the same folders of parts, the same machine.toml and the same state folder. The contract of the rows is
# stdout and the exit code: both must be the same, byte for byte; after a start the machine.toml and the copy `machine.toml.before-ext` too.
# An extension is switched by `hs ext`, which starts programs: the program hands it to the script (HS_EXT is a stand-in here).
# Not compared: the lock itself (a unit test of hobnix-core; a hardware step races it), the text on stderr of a usage error, the order of the
# lines of `parts list` in another locale (LC_ALL=C here), a `capabilities` entry that is not a text (the script writes it back as a text).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, off Linux or without python3, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_JOB_ID HS_REGISTRY HS_SETTINGS_DIR HS_CAPABILITIES_TSV_OVERLAY HS_PARTS
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_PYTHON=python3 HS_SCRIPTS="$root/scripts"
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=$WORK/core.tsv
export HS_PACKAGES_DIR=$WORK/packages HS_MACHINE_FILE=$WORK/machine.toml HS_ILOCK_DIR=$WORK/lock HS_MACHINE_CACHE=off
mkdir -p "$HS_STATE_DIR/settings" "$HS_ETC_DIR" "$HS_PACKAGES_DIR" "$HS_STATE_DIR/generated" "$HS_ILOCK_DIR"
: > "$HS_CAPABILITIES_TSV"
# the stand-in of `hs ext`: says what it was asked and succeeds, or fails when the name is `broken-ext`
cat >"$WORK/ext.sh" <<'STUB'
#!/usr/bin/env bash
printf 'stub ext %s %s\n' "$1" "$2"
[ "$2" != broken-ext ] || { printf '✗ it did not work\n' >&2; exit 1; }
STUB
export HS_EXT=$WORK/ext.sh

part() {   # part <name> [module.nix: yes] [capability.toml text]
  mkdir -p "$HS_PACKAGES_DIR/$1"
  [ "${2:-}" != yes ] || : > "$HS_PACKAGES_DIR/$1/module.nix"
  printf '%b' "${3:-}" > "$HS_PACKAGES_DIR/$1/capability.toml"
}
part metrics yes 'name = "metrics"\ntitle = "Metrics"\n'
part backup2 yes 'name = "backup2"\ntitle = "Second backup"\n'
part games no 'name = "games"\ntitle = "Games"\n'
part mail no 'name = "mail"\nextension = true\n'
part broken-ext no 'extension = true\n'
part edge-mail yes 'name = "edge-mail"\n'

machine() { printf '%s' "$1" > "$HS_MACHINE_FILE"; }
built() { printf '%s' "$1" > "$HS_CAPABILITIES_FILE"; }
seconds() { rm -f "$HS_STATE_DIR/last-rebuild-seconds"; [ -z "$1" ] || printf '%s' "$1" > "$HS_STATE_DIR/last-rebuild-seconds"; }

answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then bash "$root/scripts/part-change.sh" "$@" 2>/dev/null </dev/null; else "$bin" parts "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
state() { { cat "$HS_MACHINE_FILE" 2>/dev/null || echo "no machine.toml"; cat "$HS_STATE_DIR/machine.toml.before-ext" 2>/dev/null || echo "no copy"; } ; }
# same <what> <words...>: both tools from the same files; the answer and the files afterwards must be the same
same() {
  local what=$1; shift
  local before_machine a b fa fb
  before_machine=$(cat "$HS_MACHINE_FILE" 2>/dev/null || true)
  rm -f "$HS_STATE_DIR/machine.toml.before-ext"
  a=$(answer bash "$@"); fa=$(state)
  rm -f "$HS_STATE_DIR/machine.toml.before-ext"
  if [ -n "$before_machine" ]; then printf '%s\n' "$before_machine" > "$HS_MACHINE_FILE"; fi
  b=$(answer rust "$@"); fb=$(state)
  check_eq "$what: answer" "$a" "$b"
  check_eq "$what: files afterwards" "$fa" "$fb"
  [ -z "${before_machine:-}" ] || printf '%s\n' "$before_machine" > "$HS_MACHINE_FILE"
}

FILE='# the settings
hostName = "box"

# the parts
capabilities = ["metrics", "games"]

nic = "eth0"
'
echo "-- plans and starts"
for verb in plan start; do
  built "metrics
"; seconds ""; machine "$FILE"
  same "$verb: switch a part with a module off (red, asks for the name)" "$verb" disable metrics
  same "$verb: switch a part without a module off" "$verb" disable games
  same "$verb: switch a part on that is off" "$verb" enable backup2
  same "$verb: a part that is on already" "$verb" enable metrics
  same "$verb: a part that is off already" "$verb" disable backup2
  built ""; machine "$FILE"
  same "$verb: a part that waits for the rebuild: enable" "$verb" enable metrics
  same "$verb: a part that waits for the rebuild: disable" "$verb" disable metrics
  built "metrics
"; seconds "125"; machine "$FILE"
  same "$verb: the time of the last rebuild is said" "$verb" enable backup2
  seconds "junk"
  same "$verb: a time that is no number" "$verb" enable backup2
  seconds ""
  machine 'hostName = "box"
'
  same "$verb: a file without the list" "$verb" enable metrics
  machine 'capabilities = [
  "metrics",
  "games",
]
'
  same "$verb: a list over several lines" "$verb" disable games
  machine 'capabilities = ["metrics"]
'
  same "$verb: the last part leaves an empty list" "$verb" disable metrics
  rm -f "$HS_MACHINE_FILE"
  same "$verb: no machine.toml" "$verb" enable backup2
  machine 'capabilities = [
'
  same "$verb: a machine.toml that does not parse" "$verb" enable backup2
done

echo "-- refusals and extensions"
built ""; machine "$FILE"
for verb in plan start; do
  same "$verb: a part that does not exist" "$verb" enable nothing
  same "$verb: an edge part" "$verb" enable edge-mail
  same "$verb: a name that is none" "$verb" enable 'Bad Name'
  same "$verb: an action that is none" "$verb" toggle metrics
  same "$verb: no action" "$verb"
  same "$verb: no name" "$verb" enable
  same "$verb: more words than it takes" "$verb" enable metrics more
  same "$verb: a bad name before more words" "$verb" enable 'Bad' more
  same "$verb: an extension is handed to the script" "$verb" enable mail
  same "$verb: an extension off" "$verb" disable mail
  same "$verb: an extension that fails" "$verb" enable broken-ext
done
finish; exit $?

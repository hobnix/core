#!/usr/bin/env bash
# hs sys config plan|start sync: the Rust operation (rust:config, hobnix_core::ops "config sync", an inline change of ADR 0046 C5) and
# `config-change.sh` side by side, on the same machine.toml and the same example. The contract of the rows is stdout and the exit code:
# both must be the same, byte for byte; after a start the machine.toml, its copy `machine.toml.before-sync` and the runtime settings too (the
# start moves the settings that were lines of machine.toml out first, as `machine-sync.sh sync` does).
# Not compared: the lock itself (a unit test of hobnix-core; a hardware step races it), the text on stderr of a usage error, and an example
# that is not there (the script prints its complaint on standard output, which its caller reads as a list of new options with empty fields:
# the plan shows one option without a name; the program says nothing is new).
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_JOB_ID HS_REGISTRY HS_SETTINGS_DIR HS_ITEMS_FILE HS_SCHEMA HS_GENERATED_DIR HS_CAPABILITIES_TSV_OVERLAY
export HS_LANG=en HS_PLAIN=1 LC_ALL=C PYTHONUTF8=1 HS_PYTHON=python3 HS_SCRIPTS="$root/scripts"
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_MACHINE_FILE=$WORK/machine.toml HS_MACHINE_EXAMPLE=$root/machine.toml.example
export HS_ILOCK_DIR=$WORK/lock HS_MACHINE_CACHE=off HS_CAPABILITIES_FILE=$WORK/caps HS_PACKAGES_DIR=$WORK/packages
mkdir -p "$HS_STATE_DIR/settings" "$HS_ETC_DIR" "$HS_ILOCK_DIR" "$HS_PACKAGES_DIR"
: > "$HS_CAPABILITIES_FILE"
# `hs config migrate-settings` of the program is the script of the bash side
mkdir -p "$WORK/bin"
printf '#!/usr/bin/env bash\ncase "$*" in\n  "config migrate-settings") exec bash "%s/config.sh" migrate-settings ;;\n  "sys config check") exec bash "%s/config-read.sh" check ;;\n  *) exit 127 ;;\nesac\n' "$root/scripts" "$root/scripts" > "$WORK/bin/hs"
chmod +x "$WORK/bin/hs"; export HS_WEB_HS=$WORK/bin/hs

base() { cp "$HS_MACHINE_EXAMPLE" "$HS_MACHINE_FILE"; sed -i 's/CHANGEME/deadbeef/' "$HS_MACHINE_FILE"; }
answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then bash "$root/scripts/config-change.sh" "$@" 2>/dev/null </dev/null; else "$bin" config "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
settings_state() { local f; for f in "$HS_STATE_DIR"/settings/*; do [ -e "$f" ] && printf '%s=%s\n' "${f##*/}" "$(cat "$f")"; done; return 0; }
state() { { cat "$HS_MACHINE_FILE" 2>/dev/null || echo "no machine.toml"; cat "$HS_STATE_DIR/machine.toml.before-sync" 2>/dev/null || echo "no copy"; settings_state; }; }
same() {
  local what=$1; shift
  local keep a b fa fb
  keep=$(mktemp "$WORK/keep.XXXXXX"); cp "$HS_MACHINE_FILE" "$keep" 2>/dev/null || rm -f "$keep"
  rm -rf "$WORK/settings.keep"; cp -a "$HS_STATE_DIR/settings" "$WORK/settings.keep"
  rm -f "$HS_STATE_DIR/machine.toml.before-sync" "$HS_STATE_DIR/machine.toml.before-ext"
  a=$(answer bash "$@"); fa=$(state)
  rm -f "$HS_STATE_DIR/machine.toml.before-sync"
  rm -rf "$HS_STATE_DIR/settings"; cp -a "$WORK/settings.keep" "$HS_STATE_DIR/settings"
  if [ -f "$keep" ]; then cp "$keep" "$HS_MACHINE_FILE"; else rm -f "$HS_MACHINE_FILE"; fi
  b=$(answer rust "$@"); fb=$(state)
  rm -rf "$HS_STATE_DIR/settings"; cp -a "$WORK/settings.keep" "$HS_STATE_DIR/settings"
  check_eq "$what: answer" "$a" "$b"
  check_eq "$what: files afterwards" "$fa" "$fb"
  if [ -f "$keep" ]; then cp "$keep" "$HS_MACHINE_FILE"; rm -f "$keep"; fi
}

for verb in plan start; do
  echo "-- $verb"
  base
  same "$verb: the file is in the layout" "$verb" sync
  grep -v '^# *\(gpu\|keyMap\|timeZone\)' "$HS_MACHINE_FILE" > "$WORK/less" || true; cp "$WORK/less" "$HS_MACHINE_FILE"
  same "$verb: options are missing" "$verb" sync
  base; printf '%s\n' 'timeZone = "UTC"' 'unknownOption = 1' 'anotherTypo = "x"' >> "$HS_MACHINE_FILE"
  same "$verb: values and keys the example does not know" "$verb" sync
  base; sed -i 's/$/\r/' "$HS_MACHINE_FILE"
  same "$verb: a file saved on Windows" "$verb" sync
  base; printf 'hostName = "mine"\n' > "$HS_MACHINE_FILE"
  same "$verb: nearly everything is new" "$verb" sync
  : > "$HS_MACHINE_FILE"
  same "$verb: an empty file" "$verb" sync
  printf 'hostName = \n' > "$HS_MACHINE_FILE"
  same "$verb: a file that does not parse" "$verb" sync
  rm -f "$HS_MACHINE_FILE"
  same "$verb: no file" "$verb" sync
  base; printf '%s\n' 'language = "de"' 'webAccent = "#112233"' 'syncEveryHours = 8' >> "$HS_MACHINE_FILE"
  rm -f "$HS_STATE_DIR"/settings/*
  same "$verb: runtime settings that are lines of the file" "$verb" sync
  base; printf '%s\n' 'language = "de"' >> "$HS_MACHINE_FILE"; mkdir -p "$HS_STATE_DIR/settings"; printf 'en\n' > "$HS_STATE_DIR/settings/language"
  same "$verb: a runtime setting that has its file already" "$verb" sync
  rm -f "$HS_STATE_DIR"/settings/*
  base
  same "$verb: more words than it takes" "$verb" sync now
done
finish; exit $?

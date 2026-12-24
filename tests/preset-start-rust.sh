#!/usr/bin/env bash
# hs sys preset start: the Rust operation (rust:preset, hobnix_core::ops "preset apply", inline) and scripts/preset-change.sh start side by side. Each
# side starts from the same files (machine.toml, the settings folder, the old files of /etc/hs) and ends with: the same stdout, the same exit
# code and the same files (machine.toml, the settings, the copy machine.toml.before-preset), byte for byte. Not compared:
#   - the reason of a failed write: the script says only "the preset could not be applied", the program also names the option that failed and
#     those set before it (the test checks the status, the code and that sentence);
#   - a preset the script half reads (an unknown option, a date, a float with an exponent ...): the script goes on with the rows before the
#     broken one, the program refuses before the first write (the test checks that nothing is written and the code preset.unreadable).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, python3 or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3 (the script reads machine.toml and the presets with it)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_SCHEMA HS_ITEMS_FILE
export HS_LANG=en HS_PLAIN=1 LC_ALL=C PYTHONUTF8=1
export HS_SCRIPTS=$SCRIPTS HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_MACHINE_FILE=$WORK/machine.toml
export HS_SETTINGS_DIR=$WORK/settings HS_PRESETS_DIR=$WORK/presets
mkdir -p "$HS_PRESETS_DIR"

TEMPLATE=$WORK/template   # the files a case starts from: machine.toml (absent = none), settings/, etc/
reset() {   # reset: the template into place, as a case starts
  rm -rf "$HS_STATE_DIR" "$HS_ETC_DIR" "$HS_SETTINGS_DIR" "$HS_MACHINE_FILE"
  mkdir -p "$HS_STATE_DIR" "$HS_ETC_DIR" "$HS_SETTINGS_DIR"
  [ ! -f "$TEMPLATE/machine.toml" ] || cp -p "$TEMPLATE/machine.toml" "$HS_MACHINE_FILE"
  [ -z "$(ls -A "$TEMPLATE/settings" 2>/dev/null)" ] || cp -p "$TEMPLATE/settings"/* "$HS_SETTINGS_DIR/"
  [ -z "$(ls -A "$TEMPLATE/etc" 2>/dev/null)" ] || cp -p "$TEMPLATE/etc"/* "$HS_ETC_DIR/"
}
template() {   # template <machine.toml text or -> for none>: a new template; settings and etc are filled by setting and old
  rm -rf "$TEMPLATE"; mkdir -p "$TEMPLATE/settings" "$TEMPLATE/etc"
  [ "$1" = - ] || printf '%s' "$1" > "$TEMPLATE/machine.toml"
}
setting() { printf '%s' "$2" > "$TEMPLATE/settings/$1"; }
old() { printf '%s' "$2" > "$TEMPLATE/etc/$1"; }
preset() { printf '%s\n' "$2" > "$HS_PRESETS_DIR/$1.toml"; }

snapshot() {   # snapshot <side>: the files a start leaves, into one file
  {
    echo "== machine.toml"; cat "$HS_MACHINE_FILE" 2>/dev/null || echo "(none)"
    echo "== settings"; for f in "$HS_SETTINGS_DIR"/*; do [ -e "$f" ] && { echo "-- ${f##*/}"; cat "$f"; }; done
    echo "== copy"; cat "$HS_STATE_DIR/machine.toml.before-preset" 2>/dev/null || echo "(none)"
  } > "$WORK/$1.files" 2>&1
}
run() {   # run <side> <command...>: stdout, exit code and the files after
  local side=$1 rc=0; shift
  reset
  timeout 30 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
  snapshot "$side"
}
start() {   # start <what> <name> <stdout> <exit code>: both sides from the template; same files, same answer
  run sh bash "$SCRIPTS/preset-change.sh" start apply "$2"
  run rs "$bin" preset start apply "$2"
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc" && cmp -s "$WORK/sh.files" "$WORK/rs.files"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 500) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 500) $(head -c 300 "$WORK/rs.err") files: $(diff "$WORK/sh.files" "$WORK/rs.files" | head -c 600)"; fi
  check_eq "$1: answer and exit code" "$3 $4" "$(tr '\t\n' '  ' < "$WORK/sh.out" | sed 's/ $//') $(cat "$WORK/sh.rc")"
}
start_failed() {   # start_failed <what> <name>: a failed write: the same code, exit code and files; the reason of the program says more
  run sh bash "$SCRIPTS/preset-change.sh" start apply "$2"
  run rs "$bin" preset start apply "$2"
  if [ "$(sed '/^reason\t/d' "$WORK/sh.out")" = "$(sed '/^reason\t/d' "$WORK/rs.out")" ] && cmp -s "$WORK/sh.rc" "$WORK/rs.rc" && cmp -s "$WORK/sh.files" "$WORK/rs.files"; then pass "same but for the reason: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 500) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 500) files: $(diff "$WORK/sh.files" "$WORK/rs.files" | head -c 600)"; fi
  check_eq "$1: the script's answer" "status refused reason the preset could not be applied code preset.apply-failed 1" "$(tr '\t\n' '  ' < "$WORK/sh.out" | sed 's/ $//') $(cat "$WORK/sh.rc")"
}
files_have() { grep -qF -- "$2" "$WORK/$1.files"; }

echo "-- the shipped presets"
rm -rf "$HS_PRESETS_DIR"; cp -r "$root/presets" "$HS_PRESETS_DIR"
template $'# machine.toml\nhostName = "box"\n'
for name in minimal edge example-server; do start "the shipped preset $name, nothing of it set" "$name" "status done" 0; done
template $'hostName = "box"\nrole = "homeserver"\ngpu = "none"\n'; setting reverseProxy $'zoraxy\n'
for name in edge example-server; do start "the shipped preset $name, some of it set" "$name" "status done" 0; done
check_eq "a kept option stays: role of the edge preset is not overwritten" "role = \"homeserver\"" "$(grep '^role' "$WORK/rs.files" | head -1)"

echo "-- what is set and what is not"
rm -rf "$HS_PRESETS_DIR"; mkdir -p "$HS_PRESETS_DIR"
preset mix 'title = "Mix"
[machine]
role = "edge"
gpu = "nvidia"
capabilities = ["a", "b"]
[settings]
dashboard = "web"
backupNewShares = "false"
reverseProxy = "zoraxy"'
template $'# top\n'
start "nothing is set" mix "status done" 0
check_eq "the program wrote the options" "true" "$(files_have rs 'role = "edge"' && files_have rs 'capabilities = ["a", "b"]' && files_have rs -- 'dashboard' && echo true)"
check_eq "a copy of machine.toml is kept" "true" "$(files_have rs '== copy' && ! grep -q '(none)' <(sed -n '/== copy/,$p' "$WORK/rs.files") && echo true)"
template $'role = "x"\n# gpu = "amd"\n'
start "a key is set, a commented one is not" mix "status done" 0
template $'role = "x"\ngpu = 1\ncapabilities = []\n'; setting dashboard $'a\n'; setting reverseProxy ''
start "an empty setting file is not set" mix "status done" 0
template $'role = "x"\ngpu = 1\ncapabilities = []\n'; setting dashboard $'a\n'; setting reverseProxy $'b\n'; setting backupNewShares $'true\n'
start "everything is set: nothing changes" mix "status done" 0
check_eq "no copy of machine.toml when nothing is written" "true" "$(sed -n '/== copy/,$p' "$WORK/rs.files" | grep -q '(none)' && echo true)"
template $'role = "x"\ngpu = 1\ncapabilities = []\n'; old backup-new-shares $'on\n'
start "a setting only in the old file of /etc/hs is kept" mix "status done" 0
template -
start_failed "no machine.toml" mix
check_eq "the program refuses with the same code" "preset.apply-failed" "$(awk -F'\t' '$1 == "code" { print $2 }' "$WORK/rs.out")"
template $'this is not toml [[[\n'
run sh bash "$SCRIPTS/preset-change.sh" start apply mix; run rs "$bin" preset start apply mix
check_eq "machine.toml that does not parse: the same code and status" "$(sed -n 1p "$WORK/sh.out") $(awk -F'\t' '$1 == "code" { print $2 }' "$WORK/sh.out") $(cat "$WORK/sh.rc")" "$(sed -n 1p "$WORK/rs.out") $(awk -F'\t' '$1 == "code" { print $2 }' "$WORK/rs.out") $(cat "$WORK/rs.rc")"
check_eq "machine.toml that does not parse: the same files" "$(cat "$WORK/sh.files")" "$(cat "$WORK/rs.files")"
preset only-settings '[settings]
dashboard = "web"'
template $'role = "x"\n'
start "settings only" only-settings "status done" 0
echo "-- a second start changes nothing"
template $'# top\n'
run rs "$bin" preset start apply mix; cp "$WORK/rs.files" "$WORK/first.files"
timeout 30 "$bin" preset start apply mix >"$WORK/again.out" 2>&1; snapshot again
check_eq "the second start answers done" "status	done" "$(cat "$WORK/again.out")"
check_eq "and changes no file" "$(cat "$WORK/first.files")" "$(cat "$WORK/again.files")"

echo "-- a write that fails in the middle"
preset half '[machine]
role = "edge"
adDomain = { "a b" = 1 }
[settings]
dashboard = "web"'
template $'# top\n'
start_failed "the second machine option is no valid line: the first stays, the settings after it are not written" half
check_eq "the first option was written" "true" "$(files_have rs 'role = "edge"' && echo true)"
check_eq "no setting was written" "true" "$(sed -n '/== settings/,/== copy/p' "$WORK/rs.files" | grep -q -- '^-- ' && echo false || echo true)"
run rs "$bin" preset start apply half
check_eq "the program says which option failed and which were set" "reason	the preset could not be applied: adDomain could not be written (set before it: role)" "$(sed -n 2p "$WORK/rs.out")"

echo "-- refused before anything is written"
template $'# top\n'
start "an unknown preset" nothere "status refused reason No preset called 'nothere'. code preset.unknown" 1
start "a name that is none" "Bad_Name" "status refused reason No preset called 'Bad_Name'. code preset.unknown" 1
run sh bash "$SCRIPTS/preset-change.sh" start frobnicate mix
run rs "$bin" preset start frobnicate mix
check_eq "an unknown action is the script's: the same answer" "$(cat "$WORK/sh.out") $(cat "$WORK/sh.rc")" "$(cat "$WORK/rs.out") $(cat "$WORK/rs.rc")"
for case in 'unknown option:[machine]
role = "edge"
nonsense = 1' 'option in the wrong table:[machine]
dashboard = "web"' 'a date:[machine]
role = 2026-01-01' 'a setting list:[settings]
dashboard = ["a"]'; do
  what=${case%%:*}; preset bad "${case#*:}"
  run rs "$bin" preset start apply bad
  check_eq "$what: refused, code, and nothing written" "1 preset.unreadable true" "$(cat "$WORK/rs.rc") $(awk -F'\t' '$1 == "code" { print $2 }' "$WORK/rs.out") $(cmp -s "$WORK/rs.files" <(reset; snapshot base; cat "$WORK/base.files") && echo true)"
done

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
reset; run rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys preset start apply mix
check_eq "the row runs hobnix preset start apply mix" "preset start apply mix" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  run sh bash "$SCRIPTS/preset-change.sh" start apply mix
  run rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys preset start apply mix
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.files" "$WORK/rs.files"; then pass "hs sys preset start without the program runs preset-change.sh"
  else fail "the fallback differs: $(cat -A "$WORK/rs.out" | head -c 300)"; fi
fi
finish

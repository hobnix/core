#!/usr/bin/env bash
# The `hs` launcher (hs-command.nix, #1428 steps 7 and 10) with HS_FRONT=rust: it runs the plan of `hobnix front` and gives the same output and exit
# code as the old way; the commands of scripts/lib/front-stays-bash.txt (ADR 0033 D12) never reach hobnix; no hobnix, or one that fails,
# is the old way. The launcher is rendered from the real file with a stub for pkgs (needs nix-instantiate, skipped (77) without it); a fixture
# registry whose scripts print what they get stands in for the real rows. Binary: HOBNIX_BIN, else rust/target/debug|release/hobnix.
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v nix-instantiate >/dev/null 2>&1 || { echo "  skip  needs nix-instantiate"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_LOG HS_CALLER HS_FORCE_TTY HS_FRONT HOBNIX_FRONT_TTY
export HS_LANG=en HS_PLAIN='' HS_REGISTRY=$WORK/registry.tsv HS_PACKAGES_DIR=$WORK/packages HS_STATE_DIR=$WORK/state
mkdir -p "$WORK/packages" "$WORK/state" "$WORK/bin" "$WORK/real"
# the launcher, as the file defines it, with dir pointing at this checkout
if ! nix-instantiate --eval --raw -E "(import $root/hs-command.nix { pkgs = { writeShellScriptBin = name: text: text; }; })" > "$WORK/launcher.raw" 2> "$WORK/nix.err"; then
  fail "hs-command.nix does not evaluate: $(head -n 3 "$WORK/nix.err" | tr '\n' ' ')"; finish; exit
fi
{ echo '#!/usr/bin/env bash'; sed "s|^dir=.*|dir=$root/scripts|" "$WORK/launcher.raw"; } > "$WORK/hs"
printf '#!/bin/sh\necho 0\n' > "$WORK/bin/id"; chmod +x "$WORK/bin/id"   # the root path of the launcher
ln -s "$bin" "$WORK/real/hobnix"
cat > "$WORK/show.sh" <<'F'
#!/usr/bin/env bash
printf 'plain=%s\n' "${HS_PLAIN:-}"
for a in "$@"; do printf '[%s]\n' "$a"; done
F
printf '#!/usr/bin/env bash\necho failing\nexit 3\n' > "$WORK/fail.sh"
S=$WORK/show.sh
{
  printf 'user\tplain\t%s\t-\t-\t-\treads\n' "$S"
  printf 'user\tshare <share> show\t%s\tshow {1}\t-\t-\n' "$S"
  printf 'user\tfails\t%s\t-\t-\t-\n' "$WORK/fail.sh"
  printf 'user\tupdate\t%s\t-\t-\t-\n' "$S"
  printf 'user\tdisk <disk> recover\t%s\trecover {1}\t-\t-\n' "$S"
  printf 'sys\tsys thing\t%s\t-\t-\t-\n' "$S"
  printf 'user\tmake\t%s\tmake\t-\t-\tchanges,topic:system,topic:disks\n' "$S"
  printf 'user\tbreak\t%s\t-\t-\t-\tchanges\n' "$WORK/fail.sh"
  printf 'user\tsave\t%s\t-\t-\t-\tlong,changes,topic:shares\n' "$S"
} > "$WORK/registry.tsv"
# a hobnix that records that it was called, and one that fails
printf '#!/bin/sh\necho called >> "%s/calls"\nexec "%s" "$@"\n' "$WORK" "$bin" > "$WORK/bin/hobnix"; chmod +x "$WORK/bin/hobnix"
mkdir -p "$WORK/broken"; printf '#!/bin/sh\nexit 1\n' > "$WORK/broken/hobnix"; chmod +x "$WORK/broken/hobnix"
BASE=$WORK/bin:/usr/bin:/bin
run() {   # run <path dir for hobnix or -> <front> <words...>: output and exit code, the launcher with that PATH
  local with=$1 front=$2; shift 2
  if [ "$with" = - ]; then PATH=$BASE HS_FRONT=$front bash "$WORK/hs" "$@" 2>&1 < /dev/null
  else PATH=$with:$BASE HS_FRONT=$front bash "$WORK/hs" "$@" 2>&1 < /dev/null; fi
}
same() {   # same <words...>: the old way and the Rust front (the recording hobnix) give the same output and exit code
  local label="${*:-(nothing)}" old new rc_old rc_new
  old=$(run - "" "$@"); rc_old=$?
  new=$(run "$WORK/bin" rust "$@"); rc_new=$?
  check_eq "$label: exit code" "$rc_old" "$rc_new"
  check_eq "$label: the same lines" "$old" "$new"
}
rm -f "$WORK/calls"
same plain a b
same share media show
same fails
same sys thing x
same unknown words
check_eq "the Rust front was asked for the commands that are not on the list" 5 "$(wc -l < "$WORK/calls" 2>/dev/null || echo 0)"
rm -f "$WORK/calls"
# a change leaves the same traces: the areas read again (HS_LIVE_LOG) and the audit rows (never the arguments after the words)
export HS_EVENT_NOROOT=1 HS_AUDIT_FORCE=1 HS_CALLER=test HS_STATE_DB=$WORK/state.db
effects() {   # effects <HS_FRONT value> <words...>: the exit code, the live topics, the audit rows without their time
  local front=$1; shift
  rm -f "$WORK/live.log" "$WORK/state.db"
  PATH=$WORK/bin:$BASE HS_FRONT=$front HS_LIVE_LOG=$WORK/live.log SUDO_USER=alice bash "$WORK/hs" "$@" > /dev/null 2>&1 < /dev/null
  echo "exit $?"
  cat "$WORK/live.log" 2>/dev/null
  python3 "$root/scripts/state-db.py" audit-list 2>/dev/null | cut -f3-
}
rm -f "$WORK/calls"
for typed in "make x --password=secret" "break" "save"; do
  read -ra tw <<<"$typed"
  old=$(effects "" "${tw[@]}"); new=$(effects rust "${tw[@]}")
  check_eq "traces of a change: $typed" "$old" "$new"
done
check_eq "the traces are there (the live topics and one audit row)" "3" "$(effects rust make x | wc -l | tr -d ' ')"
check_eq "the Rust front was asked for the three changes and the one more" 4 "$(wc -l < "$WORK/calls" 2>/dev/null || echo 0)"
rm -f "$WORK/calls"
same update
same disk sda recover
check_eq "update and disk recover never reach hobnix (D12)" "" "$(cat "$WORK/calls" 2>/dev/null)"
rm -f "$WORK/calls"
check_eq "without HS_FRONT=rust hobnix is not asked" "" "$(run "$WORK/bin" "" plain a >/dev/null; cat "$WORK/calls" 2>/dev/null)"
check_eq "no hobnix at all is the old way" "$(run - '' plain a)" "$(run - rust plain a)"
check_eq "a hobnix that fails is the old way" "$(run - '' plain a)" "$(run "$WORK/broken" rust plain a)"
# a person at a terminal is asked before a system command: the launcher says so, and the plan hands the command to the shell dispatcher
check_eq "a system command at a terminal is planned for the shell dispatcher" shell "$(env -u HS_CALLER HOBNIX_FRONT_TTY=1 HS_SCRIPTS=$root/scripts "$bin" front sys thing x | tr '\0' '\n' | head -n 1)"
check_eq "without a terminal it is a plain plan" plain "$(HOBNIX_FRONT_TTY=0 HS_SCRIPTS=$root/scripts "$bin" front sys thing x | tr '\0' '\n' | head -n 1)"
finish

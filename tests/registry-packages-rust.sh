#!/usr/bin/env bash
# The rows of enabled packages (rust/hobnix-cli/src/packages.rs, #1428) are the rows scripts/lib/registry-load.sh gives: `hobnix registry` and
# `hobnix help --all` print the same bytes as `hs sys registry` and `hs help --all` with packages that are on, off, refused, in conflict
# over a word, with a protocol, and a capability package of a default repository. Run with LC_ALL=C (the Rust order is byte order).
# Binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; skipped (77) without one.
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_LOG HS_CALLER HS_REGISTRY HS_STAGE_PKG HS_STAGE_REPO
export LC_ALL=C HS_LANG=en HS_PLAIN=1
export HS_PACKAGES_DIR=$WORK/pk HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_CAPABILITIES_FILE=$WORK/capabilities HS_PACKAGE_REPOS_FILE=$WORK/repos.toml
mkdir -p "$HS_PACKAGES_DIR" "$HS_STATE_DIR/packages" "$HS_ETC_DIR"
tab() { local IFS=$'\t'; printf '%s\n' "$*"; }
pkg() { mkdir -p "$HS_PACKAGES_DIR/$1"; }
# games: an extension that is on; owns the word arcade; rows of every kind of fault
pkg games
printf 'extension = true\nwords = ["arcade", "ext", "sys", "pinball"]\n' > "$HS_PACKAGES_DIR/games/capability.toml"
{
  tab user "ext games play" "@/play.sh" - "play a game" "ein Spiel"
  tab user "arcade score" "games.sh" "score {rest}" "the scores" - reads
  tab user "pinball tilt" "games.sh" - "tilt" - "changes,topic:games"
  tab user "ext other x" "games.sh" - "wrong package" -
  tab user "ext games ../up" "../up.sh" - "dotdot" -
  tab user "ext games abs" "/bin/true" - "absolute" -
  tab user "ext games at" "@bad" - "bad at" -
  tab user "ext games rust" "rust:x" - "rust row" -
  tab user "ext games legacy" "games.sh" - "legacy flag" - "legacy:ext games play"
  tab user "ext games short" "games.sh" - "five columns"
  tab user "share steal" "games.sh" - "a core word" -
  tab user "ext games play" "games.sh" - "used twice" -
  tab sys "sys ext games list" "games.sh" "--list" "list" -
  tab sys "sys ext games start thing" "games.sh" - "start without plan" -
  tab sys "sys ext games start other" "games.sh" - "start with plan" -
  tab sys "sys ext games plan other" "games.sh" - "the plan" -
  tab sys "sys arcade stats" "games.sh" "--stats" "stats" - reads
  tab other "ext games odd" "games.sh" - "bad kind" -
} > "$HS_PACKAGES_DIR/games/commands.tsv"
# off: an extension that is off
pkg offpkg; printf 'extension = true\n' > "$HS_PACKAGES_DIR/offpkg/capability.toml"
{ tab user "ext offpkg hello" "x.sh" - "hello" -; } > "$HS_PACKAGES_DIR/offpkg/commands.tsv"
# twin: owns arcade as well, so both lose it
pkg twin; printf 'extension = true\nwords = ["arcade"]\n' > "$HS_PACKAGES_DIR/twin/capability.toml"
{ tab user "arcade twin" "x.sh" - "twin" -; tab user "ext twin ok" "x.sh" - "fine" -; } > "$HS_PACKAGES_DIR/twin/commands.tsv"
# recipes: one applied (with a protocol), one not
pkg applied; printf 'kind = "recipe"\nprotocol = [1]\n' > "$HS_PACKAGES_DIR/applied/package.toml"
{ tab user "ext applied run" "@/run.sh" - "run" -; tab user "ext applied flag" "a.sh" - "with a flag" - "reads"; tab user "ext applied dash" "a.sh" - "dash flag" - "-"; } > "$HS_PACKAGES_DIR/applied/commands.tsv"
pkg waiting; printf 'kind = "recipe"\n' > "$HS_PACKAGES_DIR/waiting/package.toml"
{ tab user "ext waiting run" "a.sh" - "run" -; } > "$HS_PACKAGES_DIR/waiting/commands.tsv"
# capp: a capability package of a default repository owns its own name; another of an added repository does not
pkg capp; printf 'kind = "capability"\nwords = ["capword"]\n' > "$HS_PACKAGES_DIR/capp/package.toml"
{ tab user "capp status" "c.sh" status "status" -; tab user "capword go" "c.sh" go "go" -; tab user "ext capp x" "c.sh" - "x" -; } > "$HS_PACKAGES_DIR/capp/commands.tsv"
pkg addedrepo; printf 'kind = "capability"\n' > "$HS_PACKAGES_DIR/addedrepo/package.toml"
{ tab user "addedrepo status" "c.sh" - "own word refused" -; tab user "ext addedrepo y" "c.sh" - "y" -; } > "$HS_PACKAGES_DIR/addedrepo/commands.tsv"
# a reserved name, and a folder that is no package
pkg list; printf 'extension = true\n' > "$HS_PACKAGES_DIR/list/capability.toml"
{ tab user "ext list x" "x.sh" - "reserved" -; } > "$HS_PACKAGES_DIR/list/commands.tsv"
pkg notapackage; : > "$HS_PACKAGES_DIR/notapackage/readme"
printf 'games\ntwin\ncapp\naddedrepo\nlist\n' > "$HS_CAPABILITIES_FILE"
printf '[package.applied]\nrepo = "added"\n[package.capp]\nrepo = "official"\n[package.addedrepo]\nrepo = "added"\n' > "$HS_STATE_DIR/packages/installed.toml"
printf '[[repo]]\nname = "official"\n' > "$HS_PACKAGE_REPOS_FILE"
same() {   # same <label> <shell words...> -- <hobnix words...>
  local label=$1; shift
  local -a sh_words=() rs_words=()
  while [ "$1" != -- ]; do sh_words+=("$1"); shift; done; shift; rs_words=("$@")
  bash "$root/scripts/lib/hs.sh" "${sh_words[@]}" > "$WORK/shell.txt" 2>/dev/null
  HS_SCRIPTS=$root/scripts "$bin" "${rs_words[@]}" > "$WORK/rust.txt" 2> "$WORK/rust.err"
  check_eq "$label: exit 0 and no stderr" "0:" "$?:$(cat "$WORK/rust.err")"
  if cmp -s "$WORK/shell.txt" "$WORK/rust.txt"; then pass "$label: the same bytes"; else fail "$label differs: $(diff "$WORK/shell.txt" "$WORK/rust.txt" | head -n 8 | tr '\n' ' ')"; fi
}
same "sys registry" sys registry -- registry
same "help --all" help --all -- help --all
same "help" help -- help
printf 'offpkg\n' >> "$HS_CAPABILITIES_FILE"; printf 'games\n' > "$HS_STATE_DIR/capabilities-off"
same "sys registry, games switched off, offpkg on" sys registry -- registry
check_eq "the fixture has rows from packages" yes "$(bash "$root/scripts/lib/hs.sh" sys registry | grep -q 'offpkg hello' && echo yes || echo no)"
rm -f "$HS_STATE_DIR/capabilities-off"
check_eq "a refused row is not in the registry" 0 "$(HS_SCRIPTS=$root/scripts "$bin" registry | grep -c 'ext other x\|ext games legacy\|share steal\|ext games short\|games abs\|games at\|games rust\|games odd')"
finish

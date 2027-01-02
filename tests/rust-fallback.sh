#!/usr/bin/env bash
# The way back without hobnix (ADR 0035): a rust: row with fallback:<script> gives the old script the arguments of the Rust program.
#   1. Every such row of the registry: the old script takes those arguments. The words the dispatcher hands over are recorded with a stand-in
#      script; the real script then runs with them and once more with a made-up word in place of the verb. The same failure both times means the
#      script does not know the row's verb. Only read, plan and refused start calls are made (every value is a name that does not exist).
#      Only the arguments are checked: a script that takes them and then calls hobnix itself (token.sh: the token store is Rust only) passes.
#   2. hs sys release show, changes list, recipes asks and recipes steps without hobnix: the lines and exit code of the Rust program, on stand-ins.
#      With a built hobnix (HOBNIX_BIN, else rust/target) the expected lines are also compared with it.
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
[ -n "$bin" ] || for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_UNIT HS_REGISTRY HS_INCUS HS_CHANGELOG_DIR
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"; finish; exit $?; fi

export HS_CALLER=test HS_LANG=en HS_PLAIN=1 LC_ALL=C PYTHONUTF8=1
export HS_STATE_DIR=$WORK/state HS_ETC_DIR=$WORK/etc HS_SETTINGS_DIR=$WORK/state/settings HS_REPO=$WORK/none
export HS_RECIPES_DIR=$WORK/recipes HS_CAPABILITIES_FILE=$WORK/caps
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
mkdir -p "$HS_SETTINGS_DIR" "$HS_ETC_DIR" "$HS_RECIPES_DIR"
: > "$HS_CAPABILITIES_FILE"
# what a script asks for before it reads its verb: a machine.toml with a key list, and an Incus in which the instance is there
export HS_MACHINE_FILE=$WORK/machine.toml
printf 'sshKeys = [ ]\n' > "$HS_MACHINE_FILE"
fake_incus "$WORK/bin/incus" <<'FAKE'
[ "$1" != query ] || echo '[]'
FAKE
export PATH=$WORK/bin:$PATH

echo "-- every rust: row with a fallback: the old script takes the row's arguments"
words=$WORK/words
mkdir -p "$words/lib"
cp "$SCRIPTS"/lib/{hs,capability,registry-load,setting,ui,i18n,refuse-code}.sh "$SCRIPTS/lib/registry.tsv" "$words/lib/"

# handed <script> <words of the command...>: the arguments the dispatcher gives the fallback script, one per line
handed() {
  local script=$1; shift
  printf 'printf "%%s\\n" "$@"\n' > "$words/$script"
  bash "$words/lib/hs.sh" "$@" </dev/null 2>/dev/null
}
# run_script <script> <args...>: output and exit code
run_script() {
  local script=$1 rc=0; shift
  timeout 60 bash "$SCRIPTS/$script" "$@" </dev/null 2>&1 || rc=$?
  echo "rc=$rc"
}
# refuses <script> <args...>: true when the script answers these arguments as it answers a verb it cannot know
refuses() {
  local script=$1 i verb="" real bogus
  shift
  local -a other=("$@")
  for ((i = 0; i < ${#other[@]}; i++)); do   # the verb: the first word that is not a value (every value here is hsnone)
    [ "${other[$i]}" = hsnone ] || { verb=${other[$i]}; other[i]=zzbogus; break; }
  done
  [ -n "$verb" ] || return 1
  real=$(run_script "$script" "$@")
  [ "${real##*rc=}" != 0 ] || return 1
  bogus=$(run_script "$script" "${other[@]}")
  [ "$real" = "${bogus//zzbogus/$verb}" ]
}

rows=0; bad=""
while IFS=$'\t' read -r _ path script args _ _ flags; do
  case "$script" in rust:*) ;; *) continue ;; esac
  case ",$flags," in *,fallback:*) ;; *) continue ;; esac
  fb=${flags#*fallback:}; fb=${fb%%,*}
  rows=$((rows + 1))
  [ "$args" != "-" ] || continue   # the row passes no word of its own: there is no verb to take
  read -ra command <<<"$(sed 's/<[^>]*>/hsnone/g' <<<"$path")"
  mapfile -t passed < <(handed "$fb" "${command[@]}")
  if [ "${#passed[@]}" -eq 0 ]; then bad="$bad|$path: the dispatcher did not reach $fb"
  elif refuses "$fb" "${passed[@]}"; then bad="$bad|$path: $fb ${passed[*]}"
  fi
done < <(grep -v '^#' "$SCRIPTS/lib/registry.tsv")
check "the registry has rust: rows with a fallback" test "$rows" -gt 0
check_eq "every old script takes the arguments of its rust: row" "" "$bad"

# the check itself: a script that knows only --show does not take `show`, one that knows `show` does
printf '[ "${1:-}" = --show ] || { echo "usage: x --show" >&2; exit 1; }\n' > "$words/only-flag.sh"
printf '[ "${1:-}" = show ] || { echo "usage: x show" >&2; exit 1; }\necho ok\n' > "$words/takes-verb.sh"
real_scripts=$SCRIPTS; SCRIPTS=$words
check "the check catches a script that does not take the verb" refuses only-flag.sh show
if refuses takes-verb.sh show; then fail "the check passes a script that takes the verb"; else pass "the check passes a script that takes the verb"; fi
SCRIPTS=$real_scripts

echo "-- the four commands without hobnix"
# same <what> <expected output with rc line> <words after hs sys...>
same() {
  local what=$1 expected=$2 rc=0 out; shift 2
  out=$(bash "$SCRIPTS/lib/hs.sh" sys "$@" </dev/null 2>/dev/null) || rc=$?
  check_eq "$what" "$expected" "$out"$'\n'"rc=$rc"
  [ -n "$bin" ] || return 0
  rc=0; out=$(HOBNIX_BIN=$bin bash "$SCRIPTS/lib/hs.sh" sys "$@" </dev/null 2>/dev/null) || rc=$?
  check_eq "$what: the Rust program says the same" "$expected" "$out"$'\n'"rc=$rc"
}
T=$'\t'

if have git; then
  export HS_REPO=$WORK/repo
  git init -q -b main "$HS_REPO"
  g() { git -C "$HS_REPO" -c user.name=t -c user.email=t@t -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
  mkdir -p "$HS_REPO/docs/changelog"
  printf 'date = "2026-12-01"\ntype = "fix"\ntitle = "One"\n' > "$HS_REPO/docs/changelog/2026-12-01-one.toml"
  g add -A; g commit -q -m one; g tag -a v1.0.0 -m x; g update-ref refs/remotes/origin/develop HEAD
  head=$(g rev-parse HEAD)
  same "hs sys release show" "channel${T}stable
installed${T}v1.0.0
offer${T}stable${T}v1.0.0${T}current
offer${T}beta${T}v1.0.0${T}current
offer${T}edge${T}origin/develop${T}current
ref${T}v1.0.0
state${T}current
signed${T}no
rc=0" release show
  same "hs sys changes list --all" "range${T}-${T}$head${T}all
entry${T}2026-12-01-one${T}2026-12-01${T}fix${T}One${T}-${T}-
rc=0" changes list --all
  same "hs sys changes list" "range${T}-${T}$head${T}newest
entry${T}2026-12-01-one${T}2026-12-01${T}fix${T}One${T}-${T}-
rc=0" changes list
else
  skip "git is missing: release show and changes list"
fi

mkdir -p "$HS_RECIPES_DIR/demo"
printf '# step: one|First page\n# ask: USER|User name|text||||one\n# input: form\n' > "$HS_RECIPES_DIR/demo/run.sh"
same "hs sys recipes asks <recipe>" "USER${T}User name${T}text${T}-${T}-${T}-
input${T}form
rc=0" recipes asks demo
same "hs sys recipes steps <recipe>" "one${T}First page${T}-${T}USER
rc=0" recipes steps demo
# a recipe named like the verb: the dispatcher hands over the word twice, a direct call gives it once
for verb in asks steps; do
  mkdir -p "$HS_RECIPES_DIR/$verb"
  cp "$HS_RECIPES_DIR/demo/run.sh" "$HS_RECIPES_DIR/$verb/run.sh"
done
asks_rows="USER${T}User name${T}text${T}-${T}-${T}-
input${T}form"
steps_rows="one${T}First page${T}-${T}USER"
same "hs sys recipes asks asks" "$asks_rows
rc=0" recipes asks asks
same "hs sys recipes steps steps" "$steps_rows
rc=0" recipes steps steps
check_eq "recipe-asks.sh asks, called directly" "$asks_rows" "$(bash "$SCRIPTS/recipe-asks.sh" asks 2>&1)"
check_eq "recipe-steps.sh steps, called directly" "$steps_rows" "$(bash "$SCRIPTS/recipe-steps.sh" steps 2>&1)"
same "hs sys recipes asks of a recipe that is not there" "
rc=1" recipes asks nothing
same "hs sys recipes steps of a recipe that is not there" "
rc=1" recipes steps nothing
finish

#!/usr/bin/env bash
# `hobnix front` (rust/hobnix-cli/src/front.rs, #1428 steps 6 and 10) plans what the shell dispatcher does, and running that plan gives the same
# output and exit code: for the plain path (a script with the built arguments) and for everything else (lib/hs.sh). The executor below is the
# one the launcher will have: Rust starts nothing (ADR 0036 SA1). A fixture registry whose scripts print what they
# get stands in for the real rows; The plan's first word says which way each command went. Binary: HOBNIX_BIN, else rust/target/debug|release/hobnix;
# skipped (77) without one.
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_LOG HS_CALLER HS_FORCE_TTY
export HS_LIVE_LOG=/dev/null HS_AUDIT_OFF=1
export HS_LANG=en HS_PLAIN='' HS_REGISTRY=$WORK/registry.tsv HS_PACKAGES_DIR=$WORK/packages HS_STATE_DIR=$WORK/state HS_SCRIPTS=$root/scripts
mkdir -p "$WORK/packages" "$WORK/state"
cat > "$WORK/show.sh" <<'F'
#!/usr/bin/env bash
printf 'plain=%s\n' "${HS_PLAIN:-}"
for a in "$@"; do printf '[%s]\n' "$a"; done
F
printf '#!/usr/bin/env bash\necho failing\nexit 3\n' > "$WORK/fail.sh"
S=$WORK/show.sh; Fl=$WORK/fail.sh
{
  printf 'user\tplain\t%s\t-\t-\t-\treads\n' "$S"
  printf 'user\tshare <share> show\t%s\tshow {1}\t-\t-\n' "$S"
  printf 'user\tdisk <disk> test\t%s\t--test {rest} {1}\t-\t-\n' "$S"
  printf 'user\tflag\t%s\tgo {?--dry-run} {?--repo=}\t-\t-\n' "$S"
  printf 'user\tfails\t%s\t-\t-\t-\n' "$Fl"
  printf 'user\tslow\t%s\t-\t-\t-\tlong\n' "$S"
  printf 'user\tmake\t%s\tmake\t-\t-\tchanges,topic:system\n' "$S"
  printf 'user\tsave\t%s\t-\t-\t-\tlong,changes\n' "$S"
  printf 'user\tlegacy\t%s\t-\t-\t-\tlegacy:ext x legacy\n' "$S"
  printf 'sys\tsys thing\t%s\t-\t-\t-\n' "$S"
} > "$WORK/registry.tsv"
planned=
via_rust() {   # via_rust <words...>: run the plan of `hobnix front` as the launcher does
  local -a plan
  mapfile -d '' -t plan < <("$bin" front "$@")
  planned=${plan[0]:-none}
  # the plan: way, HS_PLAIN, typed words, flags, path, then the program (the side effects of a change are tests/front-launcher.sh)
  if [ "${plan[1]:-0}" = 1 ]; then HS_PLAIN=1 "${plan[@]:5}"; else "${plan[@]:5}"; fi
}
same() {   # same <expected plan: plain|shell> <words...>
  local way=$1 label rc_s rc_r; shift
  label="${*:-(nothing)}"
  bash "$root/scripts/lib/hs.sh" "$@" > "$WORK/shell.txt" 2>&1 < /dev/null; rc_s=$?
  via_rust "$@" > "$WORK/rust.txt" 2>&1 < /dev/null; rc_r=$?
  check_eq "$label: exit code" "$rc_s" "$rc_r"
  if cmp -s "$WORK/shell.txt" "$WORK/rust.txt"; then pass "$label: the same lines"; else fail "$label differs: $(diff "$WORK/shell.txt" "$WORK/rust.txt" | head -n 4 | tr '\n' ' ')"; fi
  planned=$("$bin" front "$@" < /dev/null | tr '\0' '\n' | head -n 1)
  check_eq "$label: planned the $way way" "$way" "$planned"
}
same plain plain a b
same plain share media show
same plain disk sda test short
same plain flag --dry-run
same plain flag --repo /r
same plain fails
same plain sys thing x
export HS_CALLER=test
same plain sys thing x
unset HS_CALLER
same shell share media show --x
same shell flag --force
same plain slow
same change make x
same change save
same shell legacy
same shell unknown words
same shell sys registry
finish

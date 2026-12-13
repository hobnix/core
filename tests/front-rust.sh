#!/usr/bin/env bash
# `hobnix front` (rust/hobnix-cli/src/front.rs, #1428 step 6) does what the shell dispatcher does: the same output and exit code for the
# plain path (which it runs itself) and for everything else (which it hands to lib/hs.sh). A fixture registry whose scripts print what they
# get stands in for the real rows; HOBNIX_LOG=debug says which way each command went. Binary: HOBNIX_BIN, else rust/target/debug|release/hobnix;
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
  printf 'sys\tsys thing\t%s\t-\t-\t-\n' "$S"
} > "$WORK/registry.tsv"
same() {   # same <expected path: plain|shell> <words...>
  local way=$1 label rc_s rc_r; shift
  label="${*:-(nothing)}"
  bash "$root/scripts/lib/hs.sh" "$@" > "$WORK/shell.txt" 2>&1 < /dev/null; rc_s=$?
  "$bin" front "$@" > "$WORK/rust.txt" 2>&1 < /dev/null; rc_r=$?
  check_eq "$label: exit code" "$rc_s" "$rc_r"
  if cmp -s "$WORK/shell.txt" "$WORK/rust.txt"; then pass "$label: the same lines"; else fail "$label differs: $(diff "$WORK/shell.txt" "$WORK/rust.txt" | head -n 4 | tr '\n' ' ')"; fi
  HOBNIX_LOG=debug "$bin" front "$@" 2>&1 >/dev/null < /dev/null | grep -q "path=\"\?$way" && pass "$label: went the $way way" || fail "$label: did not go the $way way"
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
same shell slow
same shell unknown words
same shell sys registry
finish

#!/usr/bin/env bash
# hs pkg remove: the Rust operation (`hobnix pkg start remove`, hobnix_core::ops "pkg remove") and `pkg.sh remove` on the same installed packages,
# each in its own state folder. What is left must be the same: current/, installed.toml, the events files, the switch lists and the secrets. Also
# compared: which packages stay. The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; else skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
have python3 || { skip "needs python3"; finish; exit 0; }
unset HOBNIX_LOG HS_CALLER HS_UNIT HS_REQUEST_ID
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts HS_SETTINGS_DIR=$WORK/settings HS_PKG_SECRET_LOG=$WORK/secret.log
export HS_JOBS_DIR=$WORK/jobs HS_ILOCK_DIR=$WORK/locks HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_RUN_DIR=$WORK/run
mkdir -p "$HS_PACKAGES_ROOT/config" "$HS_SETTINGS_DIR" "$WORK/bin" "$HS_JOBS_DIR" "$HS_ILOCK_DIR" "$HS_RUN_DIR"
printf '[[repo]]\nname = "official"\nurl = "u"\nindex = "i"\ncore = ["kernel-part"]\n' > "$HS_PACKAGES_ROOT/config/package-repos.toml"

setup() {   # the same installed packages for both sides: a recipe with a secret and events, one that needs it, a switched-on extension, a core one
  local side s p
  for side in sh rs; do
    s=$WORK/$side; rm -rf "$s"; mkdir -p "$s/packages/current" "$s/pkg-events" "$s/pkg-secrets/alpha" "$WORK/nixos-$side"
    : > "$s/packages/installed.toml"
    for p in "alpha recipe" "beta recipe" "gamma capability" "kernel-part recipe" "delta capability"; do
      set -- $p
      mkdir -p "$s/packages/current/$1"
      printf 'name = "%s"\nversion = "1.0.0"\nkind = "%s"\nrequires_core = ">=1"\n' "$1" "$2" > "$s/packages/current/$1/package.toml"
      printf '[package.%s]\nversion = "1.0.0"\nrepo = "official"\ncommit = "%040d"\ntag = "v1.0.0"\n\n' "$1" 1 >> "$s/packages/installed.toml"
    done
    printf 'requires = ["delta"]\n' >> "$s/packages/current/beta/package.toml"
    printf 'a\n' > "$s/pkg-events/alpha.tsv"
    printf 'topsecret\n' > "$s/pkg-secrets/alpha/token"
    printf 'gamma\n' > "$s/capabilities-on"; printf 'alpha\nother\n' > "$s/capabilities-off"
    printf 'delta\n' >> "$s/capabilities-on"
  done
}

cat > "$WORK/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
extra=()
while [ $# -gt 0 ]; do case "$1" in
  --setenv=*) extra+=("${1#--setenv=}") ;;
  --) shift; break ;; esac; shift; done
env "${extra[@]}" "HS_STATE_DIR=@WORK@/rs" "HS_PACKAGES_ROOT=@WORK@/tree" "HS_SCRIPTS=@SCRIPTS@" "HS_NIXOS_DIR=@WORK@/nixos-rs" "HS_PKG_EVENTS_DIR=@WORK@/rs/pkg-events" \
  "HS_SETTINGS_DIR=@WORK@/settings" "HS_PKG_SECRET_LOG=@WORK@/secret.log" "HS_ILOCK_DIR=@WORK@/locks" "HS_LOCK=@WORK@/bulk.lock" "HS_LOCK_ADMIN=@WORK@/bulk.admin" "$@" >"@WORK@/unit.out" 2>&1 || true
FAKE
printf '#!/usr/bin/env bash\nexit 3\n' > "$WORK/bin/systemctl"
sed -i "s#@WORK@#$WORK#g; s#@SCRIPTS@#$HS_SCRIPTS#g" "$WORK/bin/systemd-run"
chmod +x "$WORK"/bin/*
export PATH=$WORK/bin:$PATH

sh_remove() { HS_STATE_DIR=$WORK/sh HS_NIXOS_DIR=$WORK/nixos-sh HS_PKG_EVENTS_DIR=$WORK/sh/pkg-events timeout 120 bash "$root/scripts/pkg.sh" remove "$1" --confirm-name "$1" </dev/null >"$WORK/sh.out" 2>&1; }
rs() { rm -f "$HS_JOBS_DIR"/*; : > "$WORK/unit.out"; HS_STATE_DIR=$WORK/rs HS_NIXOS_DIR=$WORK/nixos-rs HS_PKG_EVENTS_DIR=$WORK/rs/pkg-events timeout 120 "$bin" pkg "$@" </dev/null >"$WORK/rs.out" 2>&1; }
left() {   # left <side>
  (cd "$WORK/$1" || exit 0
   find packages/current pkg-events pkg-secrets -type f 2>/dev/null | sort
   cat packages/installed.toml capabilities-on capabilities-off 2>/dev/null)
}
same() { check_eq "$1" "$(left sh)" "$(left rs)"; }
check_said() { check_eq "$1" yes "$(grep -rF -- "$2" "$HS_JOBS_DIR" "$WORK/unit.out" "$WORK/rs.out" >/dev/null 2>&1 && echo yes || cat "$WORK/rs.out" "$WORK/unit.out" 2>/dev/null)"; }

echo "-- a recipe with a secret and events is removed"
setup
sh_remove alpha || fail "the script removes: $(cat "$WORK/sh.out")"
rs start remove alpha --confirm alpha
check_eq "it answers with a job" "status	started" "$(head -n 1 "$WORK/rs.out")"
check_eq "the folder is gone" "gone" "$([ -e "$WORK/rs/packages/current/alpha" ] || echo gone)"
same "the same files, records, lists and secrets"

echo "-- what stays"
setup
stays() {   # stays <what> <name> <code>
  check_eq "$1: the script refuses" refused "$(sh_remove "$2" && echo removed || echo refused)"
  rs start remove "$2" --confirm "$2"
  check_said "$1: the program refuses" "code	$3"
}
stays "a switched-on extension" gamma pkg.remove-refused
stays "one that a package that is on needs" delta pkg.remove-refused
stays "one that was never installed" nothere pkg.not-installed
rs start remove kernel-part --confirm kernel-part
check_said "a package the server refers to by name" "code	pkg.core"
rs start remove beta
check_said "a removal without the name" "type the name (beta)"
same "nothing was changed"

finish

#!/usr/bin/env bash
# hs pkg secret set: the Rust operation (`hobnix pkg start secret-set`, hobnix_core::ops "pkg secret set") and `pkg.sh secret set`, each in its own
# state folder. What is kept must be the same and readable by root only. Also checked: what is refused, and that the value is never in the job's
# files. The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; else skipped (77).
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
export HS_CREDENTIAL_DIR=$WORK/staged HS_JOBS_DIR=$WORK/jobs HS_ILOCK_DIR=$WORK/locks HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_RUN_DIR=$WORK/run
mkdir -p "$HS_PACKAGES_ROOT/config" "$HS_SETTINGS_DIR" "$WORK/bin" "$HS_JOBS_DIR" "$HS_ILOCK_DIR" "$HS_RUN_DIR"
printf '[[repo]]\nname = "official"\nurl = "u"\nindex = "i"\ncore = ["kernel-part"]\n' > "$HS_PACKAGES_ROOT/config/package-repos.toml"

cat > "$WORK/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
extra=()
cred=@WORK@/cred; rm -rf "$cred"; mkdir -p "$cred"
while [ $# -gt 0 ]; do case "$1" in
  --setenv=*) extra+=("${1#--setenv=}") ;;
  --property=LoadCredential=*) c=${1#--property=LoadCredential=}; cp "${c#*:}" "$cred/${c%%:*}" ;;
  --) shift; break ;; esac; shift; done
env "${extra[@]}" "CREDENTIALS_DIRECTORY=$cred" "HS_STATE_DIR=@WORK@/rs" "HS_PACKAGES_ROOT=@WORK@/tree" "HS_SCRIPTS=@SCRIPTS@" "HS_NIXOS_DIR=@WORK@/nixos-rs" "HS_PKG_EVENTS_DIR=@WORK@/rs/pkg-events" \
  "HS_SETTINGS_DIR=@WORK@/settings" "HS_PKG_SECRET_LOG=@WORK@/secret.log" "HS_ILOCK_DIR=@WORK@/locks" "HS_LOCK=@WORK@/bulk.lock" "HS_LOCK_ADMIN=@WORK@/bulk.admin" "$@" >"@WORK@/unit.out" 2>&1 || true
FAKE
printf '#!/usr/bin/env bash\nexit 3\n' > "$WORK/bin/systemctl"
sed -i "s#@WORK@#$WORK#g; s#@SCRIPTS@#$HS_SCRIPTS#g" "$WORK/bin/systemd-run"
chmod +x "$WORK"/bin/*
export PATH=$WORK/bin:$PATH

for side in sh rs; do
  mkdir -p "$WORK/$side/packages/current/alpha"
  printf 'name = "alpha"\nversion = "1.0.0"\nkind = "recipe"\nrequires_core = ">=1"\n\n[[secret]]\nname = "token"\nkind = "line"\nlabel = "Token"\nwhy = "It signs in."\n' > "$WORK/$side/packages/current/alpha/package.toml"
done
sh_set() { HS_STATE_DIR=$WORK/sh timeout 120 bash "$root/scripts/pkg.sh" secret set alpha "$1" >"$WORK/sh.out" 2>&1; }
rs() { rm -f "$HS_JOBS_DIR"/*; : > "$WORK/unit.out"; HS_STATE_DIR=$WORK/rs timeout 120 "$bin" pkg "$@" >"$WORK/rs.out" 2>&1; }
left() { (cd "$WORK/$1" && find pkg-secrets -printf '%p %m %y\n' 2>/dev/null | sort && cat pkg-secrets/alpha/* 2>/dev/null); }
same() { check_eq "$1" "$(left sh)" "$(left rs)"; }
check_said() { check_eq "$1" yes "$(grep -rF -- "$2" "$HS_JOBS_DIR" "$WORK/unit.out" "$WORK/rs.out" >/dev/null 2>&1 && echo yes || cat "$WORK/rs.out" "$WORK/unit.out" 2>/dev/null)"; }

echo "-- the plan"
rs plan secret-set alpha token </dev/null
check_said "it names the secret" "heading	set the secret token of alpha"
check_said "without a vault it says so" "There is no vault"

echo "-- a value is set"
sh_set token <<<"s3cret-value-one" || fail "the script sets: $(cat "$WORK/sh.out")"
rs start secret-set alpha token <<<"s3cret-value-one"
check_eq "it answers with a job" "status	started" "$(head -n 1 "$WORK/rs.out")"
same "the same file, modes and value"
check_eq "the value is not in the job's files or output" absent "$(grep -rF s3cret-value "$HS_JOBS_DIR" "$WORK/unit.out" "$WORK/rs.out" "$WORK/secret.log" >/dev/null 2>&1 && echo present || echo absent)"

echo "-- what is refused"
rs start secret-set alpha other <<<"x"
check_said "a secret the package does not declare" "code	pkg.secret-unknown"
rs start secret-set alpha token </dev/null
check_said "no value" "no value was given"
rs start secret-set alpha token <<<"$(printf 'two\nlines')"
if sh_set token <<<"$(printf 'two\nlines')"; then fail "the script takes two lines for a line"; fi
check_said "two lines where one is asked for fail the job" '"state": "failed"'
same "the value before stays"

finish

#!/usr/bin/env bash
# hs pkg repo add and remove: the Rust operations (`hobnix pkg start repo-add|repo-remove`, hobnix_core::ops "pkg repo add" and "pkg repo remove")
# and `pkg.py repo add` + `fetch` and `repo remove` (python, as `hs sys pkg start repo-add` calls them), each in its own state folder. What is kept
# must be the same: repos.toml, the allowed signers and the clone. Also checked: what is refused and that a repository nothing can be read from is
# not kept. The binary: HOBNIX_BIN, else
# rust/target/debug|release/hobnix; else skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
have git || { skip "needs git"; finish; exit 0; }
have ssh-keygen || { skip "needs ssh-keygen"; finish; exit 0; }
have python3 || { skip "needs python3"; finish; exit 0; }
unset HOBNIX_LOG HS_CALLER HS_UNIT HS_NIXOS_DIR HS_REQUEST_ID
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts HS_SETTINGS_DIR=$WORK/settings
export HS_JOBS_DIR=$WORK/jobs HS_ILOCK_DIR=$WORK/locks HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_RUN_DIR=$WORK/run
mkdir -p "$HS_PACKAGES_ROOT/config/trusted-keys" "$HS_SETTINGS_DIR" "$WORK/bin" "$HS_JOBS_DIR" "$HS_ILOCK_DIR" "$HS_RUN_DIR"
ssh-keygen -q -t ed25519 -N '' -f "$WORK/good" -C ci >/dev/null
ssh-keygen -q -t ed25519 -N '' -f "$WORK/bad" -C ci >/dev/null
printf 'ci@test namespaces="hobnix-index" %s\n' "$(cut -d' ' -f1,2 "$WORK/good.pub")" > "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers"
printf '[[repo]]\nname = "official"\nurl = "u"\nindex = "i"\nreplaces = ["recipes"]\n' > "$HS_PACKAGES_ROOT/config/package-repos.toml"

T=$WORK/tags; mkdir -p "$T"
git -C "$T" init -q . && git -C "$T" config user.email t@t && git -C "$T" config user.name t && git -C "$T" config commit.gpgsign false
printf '[package.other]\nversion = "1.0.0"\nkind = "recipe"\npath = "recipes/other"\nrequires_core = ">=1"\n' > "$T/index.toml"
git -C "$T" add -A && git -C "$T" commit -q -m one
git -C "$T" -c gpg.format=ssh -c user.signingkey="$WORK/good" tag -s -m v1 v1.0.0
export HS_PKG_ALLOW_LOCAL=1
mkdir -p "$WORK/sh" "$WORK/rs"

# systemd-run: the unit runs at once with the settings of the test; what it says is kept; systemctl says nothing is active
cat > "$WORK/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
extra=()
while [ $# -gt 0 ]; do case "$1" in
  --setenv=*) extra+=("${1#--setenv=}") ;;
  --) shift; break ;; esac; shift; done
env "${extra[@]}" "HS_STATE_DIR=@WORK@/rs" "HS_PACKAGES_ROOT=@WORK@/tree" "HS_SCRIPTS=@SCRIPTS@" "HS_PKG_ALLOW_LOCAL=1" \
  "HS_SETTINGS_DIR=@WORK@/settings" "HS_ILOCK_DIR=@WORK@/locks" "HS_LOCK=@WORK@/bulk.lock" "HS_LOCK_ADMIN=@WORK@/bulk.admin" "$@" >"@WORK@/unit.out" 2>&1 || true
FAKE
printf '#!/usr/bin/env bash\nexit 3\n' > "$WORK/bin/systemctl"
sed -i "s#@WORK@#$WORK#g; s#@SCRIPTS@#$HS_SCRIPTS#g" "$WORK/bin/systemd-run"
chmod +x "$WORK"/bin/*
export PATH=$WORK/bin:$PATH

py() { HS_STATE_DIR=$WORK/sh timeout 120 python3 -I "$root/scripts/pkg.py" "$@" </dev/null >"$WORK/sh.out" 2>&1; }
rs() { rm -f "$HS_JOBS_DIR"/*; : > "$WORK/unit.out"; HS_STATE_DIR=$WORK/rs timeout 120 "$bin" pkg "$@" >"$WORK/rs.out" 2>&1; }
left() {   # left <side>
  (cd "$WORK/$1/packages" 2>/dev/null || exit 0
   [ -f repos.toml ] && cat repos.toml
   for f in keys/* index/*/live/index.json; do [ -f "$f" ] && { echo "$f"; cat "$f"; }; done
   for c in repos/*; do [ -d "$c" ] && printf '%s %s\n' "$c" "$(git -C "$c" cat-file --batch-all-objects --batch-check='%(objectname)' | sort | sha256sum | cut -c1-16)"; done)
}
same() { check_eq "$1" "$(left sh)" "$(left rs)"; }
said() { grep -rF -- "$1" "$HS_JOBS_DIR" "$WORK/unit.out" "$WORK/rs.out" >/dev/null 2>&1; }   # the steps and the end of the job
check_said() { check_eq "$1" yes "$(said "$2" && echo yes || cat "$WORK/rs.out" "$WORK/unit.out" "$HS_JOBS_DIR"/* 2>/dev/null)"; }
signers() { printf 'release@%s namespaces="git" %s\n' "$1" "$(cut -d' ' -f1,2 "$WORK/$2.pub")" > "$WORK/$1.signers"; }
add() { rs start repo-add "$1" "$T" --confirm "$1" <<<"$(cat "$WORK/${2:-good}.pub")"; }

echo "-- a repository is added and fetched"
signers mine good
py repo add mine "$T" --key "$WORK/mine.signers" || fail "the script adds: $(cat "$WORK/sh.out")"
py fetch mine || fail "the script fetches: $(cat "$WORK/sh.out")"
add mine
check_eq "it answers with a job" "status	started" "$(head -n 1 "$WORK/rs.out")"
same "the same list, key and clone"

echo "-- one whose release another key signed is not kept"
add other bad
check_said "the job says why" "the repository was not kept"
same "nothing of it is left"

echo "-- what is refused before a job"
add mine
check_said "a name that is taken" "code	pkg.repo-exists"
add recipes
check_said "a name a default repository took over" "took over the old repository"
rs start repo-add third "$T" <<<"$(cat "$WORK/good.pub")"
check_said "an add without the name fails" "type the name (third)"
same "nothing is written"
rs start repo-remove official --confirm official
check_said "a default repository stays" "code	pkg.repo-default"
rs start repo-remove nothere --confirm nothere
check_said "an unknown one" "code	pkg.repo-unknown"
rs plan repo-remove mine
check_said "the plan of a removal asks for the name" "confirm_name	mine"

echo "-- a repository is removed"
py repo remove mine || fail "the script removes: $(cat "$WORK/sh.out")"
rs start repo-remove mine --confirm mine
same "the row, the key and the clone are gone"

finish

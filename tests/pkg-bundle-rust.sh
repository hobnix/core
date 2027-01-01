#!/usr/bin/env bash
# hs sys pkg bundle: the Rust operation (`hobnix pkg plan|start bundle`, hobnix_core::ops "pkg bundle") and scripts/pkg-bundle.sh on the same
# signed index, each in its own state folder, checkout and machine.toml. The plan and the refusals must be the same lines, and a run must leave the
# same packages, vendored modules and capability list. The rebuild is a stand-in that takes the instance lock as rebuild.sh does, so it also shows
# that the job's lock reaches it. The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; else skipped (77).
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
printf 'ci@test namespaces="hobnix-index" %s\n' "$(cut -d' ' -f1,2 "$WORK/good.pub")" > "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers"
printf '[[repo]]\nname = "official"\nurl = "https://x/official"\nindex = "https://x/index.json"\n' > "$HS_PACKAGES_ROOT/config/package-repos.toml"

export HS_BUNDLE_NET=ok HS_LOCKED_MARKER=$WORK/locked HS_MACHINE_CACHE_TTL=0
R=$WORK/clone; mkdir -p "$R/capabilities/games" "$R/capabilities/streams"
git -C "$R" init -q . && git -C "$R" config user.email t@t && git -C "$R" config user.name t && git -C "$R" config commit.gpgsign false
cap() {   # cap <name> <requires> <extra line>
  printf 'name = "%s"\nversion = "1.0.0"\nkind = "capability"\nrequires_core = ">=1"\ntitle = "%s"\ndescription = "For the test."\nhelp = "For the test."\nhelp_de = "Fuer den Test."\nrequires = [%s]\n%s\n' "$1" "$1" "$2" "$3" > "$R/capabilities/$1/package.toml"
}
cap streams '' ''
cap games '"streams"' 'module = "games.nix"'
printf '{ ... }: { }\n' > "$R/capabilities/games/games.nix"
git -C "$R" add -A && git -C "$R" commit -q -m one; one=$(git -C "$R" rev-parse HEAD)
tree_of() { python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import pkg_index; print(pkg_index.tree_hash(sys.argv[2]))' "$root/scripts/lib" "$R/capabilities/$1"; }
entry() { printf '"%s":{"kind":"capability","version":"1.0.0","commit":"%s","tree":"%s","tag":"v1.0.0","requires_core":">=1","path":"capabilities/%s","yanked":false,"core":false,"needs":[],"meta":{"title":"%s"}}' "$1" "$one" "$(tree_of "$1")" "$1" "$1"; }
for side in sh rs; do
  live=$WORK/$side/packages/index/official/live; mkdir -p "$live" "$WORK/$side/packages/repos" "$WORK/nixos-$side"
  cp -r "$R" "$WORK/$side/packages/repos/official"
  printf '{"format":1,"serial":1,"generated":"2026-12-01T00:00:00Z","expires":"2099-12-20T00:00:00Z","repo":"official","packages":{%s,%s}}' "$(entry games)" "$(entry streams)" > "$live/index.json"
  ssh-keygen -q -Y sign -f "$WORK/good" -n hobnix-index "$live/index.json" 2>/dev/null
  printf 'capabilities = []\n' > "$WORK/machine-$side.toml"
done

# the stand-in of rebuild.sh: what it does first is to take all instances
cat > "$WORK/rebuild.sh" <<FAKE
#!/usr/bin/env bash
. "$root/scripts/lib/ilock.sh"
ilock_hold_for_switch
echo rebuilt >> "\${HS_STATE_DIR}/rebuilds"
FAKE
mkdir -p "$WORK/jl"
printf 'hs_job() { shift 3; "$@" >"%s/job.out" 2>&1 || true; echo hs-job-test; }\n' "$WORK" > "$WORK/jl/job.sh"
export HS_REBUILD=$WORK/rebuild.sh
cat > "$WORK/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
extra=()
while [ $# -gt 0 ]; do case "$1" in
  --setenv=*) extra+=("${1#--setenv=}") ;;
  --) shift; break ;; esac; shift; done
env "${extra[@]}" "HS_STATE_DIR=@WORK@/rs" "HS_NIXOS_DIR=@WORK@/nixos-rs" "HS_MACHINE_FILE=@WORK@/machine-rs.toml" "HS_PKG_EVENTS_DIR=@WORK@/rs/pkg-events" "HS_BUNDLE_NET=ok" "HS_LOCKED_MARKER=@WORK@/locked" "HS_REBUILD=@WORK@/rebuild.sh" "HS_PACKAGES_ROOT=@WORK@/tree" "HS_ILOCK_DIR=@WORK@/locks" "$@" >"@WORK@/unit.out" 2>&1 || true
FAKE
printf '#!/usr/bin/env bash\nexit 3\n' > "$WORK/bin/systemctl"
sed -i "s#@WORK@#$WORK#g" "$WORK/bin/systemd-run"
chmod +x "$WORK"/bin/* "$WORK/rebuild.sh"
export PATH=$WORK/bin:$PATH

on_side() { HS_STATE_DIR=$WORK/$1 HS_NIXOS_DIR=$WORK/nixos-$1 HS_MACHINE_FILE=$WORK/machine-$1.toml HS_PKG_EVENTS_DIR=$WORK/$1/pkg-events "${@:2}"; }
sh_rc=0; rs_rc=0
both() {   # both <verb> <names>
  rm -f "$HS_JOBS_DIR"/*
  sh_rc=0; on_side sh env HS_JOB_LIB="$WORK/jl/job.sh" timeout 300 bash "$root/scripts/pkg-bundle.sh" "$1" "$2" >"$WORK/sh.out" 2>"$WORK/sh.err" </dev/null || sh_rc=$?
  rs_rc=0; on_side rs timeout 300 "$bin" pkg "$1" bundle "$2" >"$WORK/rs.out" 2>"$WORK/rs.err" </dev/null || rs_rc=$?
}
same_lines() {   # same_lines <what>
  check_eq "$1: the same exit code" "$sh_rc" "$rs_rc"
  check_eq "$1: the same lines" "$(cat "$WORK/sh.out")" "$(cat "$WORK/rs.out")"
}

echo "-- the plan"
both plan games
same_lines "a package that requires another"
check_eq "the required one comes first" "step	install streams 1.0.0 from the signed release of official" "$(grep -m1 '^step' "$WORK/rs.out")"

echo "-- refusals"
both plan nothing;        same_lines "an unknown package"
both plan 'A,b';          same_lines "not a list of names"
HS_BUNDLE_NET=fail both plan games; same_lines "no network"
: > "$WORK/locked"; both plan games; same_lines "locked storage"; rm -f "$WORK/locked"

echo "-- start"
both start games
check_eq "the script starts one job" "status	started" "$(head -n 1 "$WORK/sh.out")"
check_eq "the program starts one job" "status	started" "$(head -n 1 "$WORK/rs.out")"
left() {   # left <side>
  (cd "$WORK/$1" && find packages/current -type f | sort && sed '/^$/d' packages/installed.toml)
  (cd "$WORK/nixos-$1" && find vendor -type f | sort && cat vendor/capabilities.lock)
  grep capabilities "$WORK/machine-$1.toml"
  cat "$WORK/$1/rebuilds" 2>/dev/null
}
check_eq "the same packages, vendored module, list and one rebuild" "$(left sh)" "$(left rs)"
check_eq "the rebuild ran with the job's lock" rebuilt "$(cat "$WORK/rs/rebuilds" 2>/dev/null || { cat "$HS_JOBS_DIR"/* "$WORK/unit.out"; })"

echo "-- done already"
both plan games;          same_lines "everything installed and on"

finish

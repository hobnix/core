#!/usr/bin/env bash
# hs pkg fetch: the Rust operation (`hobnix pkg start fetch`, hobnix_core::ops "pkg fetch") and `pkg.py fetch` (python) on the same signed index
# and the same repository of tags, each in its own state folder. What is kept must be the same: the accepted index and its signature, the serial floor,
# the list of commits that could not be had and the commits of the clones. Also checked: what is refused. The binary: HOBNIX_BIN, else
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
mkdir -p "$HS_PACKAGES_ROOT/config/trusted-keys" "$HS_SETTINGS_DIR" "$WORK/bin" "$HS_JOBS_DIR" "$HS_ILOCK_DIR" "$HS_RUN_DIR" "$WORK/served"
ssh-keygen -q -t ed25519 -N '' -f "$WORK/good" -C ci >/dev/null
ssh-keygen -q -t ed25519 -N '' -f "$WORK/bad" -C ci >/dev/null
printf 'ci@test namespaces="hobnix-index" %s\n' "$(cut -d' ' -f1,2 "$WORK/good.pub")" > "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers"
printf '[[repo]]\nname = "official"\nurl = "%s"\nindex = "%s"\n' "$WORK/origin" "$WORK/served/index.json" > "$HS_PACKAGES_ROOT/config/package-repos.toml"

# the repository of the packages: one commit on the branch, one that no branch reaches
R=$WORK/origin; mkdir -p "$R/recipes/files"
git -C "$R" init -q . && git -C "$R" config user.email t@t && git -C "$R" config user.name t && git -C "$R" config commit.gpgsign false
git -C "$R" config uploadpack.allowAnySHA1InWant true
printf 'name = "files"\nversion = "1.0.0"\nkind = "recipe"\nrequires_core = ">=1"\n' > "$R/recipes/files/package.toml"
git -C "$R" add -A && git -C "$R" commit -q -m one; one=$(git -C "$R" rev-parse HEAD)
gone=0123456789012345678901234567890123456789

publish() {   # publish <serial> <commit> [expires] [key]
  printf '{"format":1,"serial":%s,"generated":"2026-01-01T00:00:00Z","expires":"%s","repo":"official","packages":{"files":{"kind":"recipe","version":"1.0.0","commit":"%s","tree":"sha256:%064d","tag":"v1.0.0","requires_core":">=1","path":"recipes/files","yanked":false,"core":false,"needs":[],"meta":{"title":"T"}}}}' \
    "$1" "${3:-2099-12-20T00:00:00Z}" "$2" 0 > "$WORK/served/index.json"
  rm -f "$WORK/served/index.json.sig"; ssh-keygen -q -Y sign -f "$WORK/${4:-good}" -n hobnix-index "$WORK/served/index.json" 2>/dev/null
}
mkdir -p "$WORK/sh" "$WORK/rs"

# systemd-run: the unit runs at once with the settings of the test; what it says is kept; systemctl says nothing is active
cat > "$WORK/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
extra=()
while [ $# -gt 0 ]; do case "$1" in
  --setenv=*) extra+=("${1#--setenv=}") ;;
  --) shift; break ;; esac; shift; done
env "${extra[@]}" "HS_STATE_DIR=@WORK@/rs" "HS_PACKAGES_ROOT=@WORK@/tree" "HS_SCRIPTS=@SCRIPTS@" \
  "HS_SETTINGS_DIR=@WORK@/settings" "HS_ILOCK_DIR=@WORK@/locks" "HS_LOCK=@WORK@/bulk.lock" "HS_LOCK_ADMIN=@WORK@/bulk.admin" "$@" >"@WORK@/unit.out" 2>&1 || true
FAKE
printf '#!/usr/bin/env bash\nexit 3\n' > "$WORK/bin/systemctl"
sed -i "s#@WORK@#$WORK#g; s#@SCRIPTS@#$HS_SCRIPTS#g" "$WORK/bin/systemd-run"
chmod +x "$WORK"/bin/*
export PATH=$WORK/bin:$PATH

py_fetch() { HS_STATE_DIR=$WORK/sh timeout 120 python3 -I "$root/scripts/pkg.py" fetch "$@" </dev/null >"$WORK/sh.out" 2>&1; }
rs_fetch() { rm -f "$HS_JOBS_DIR"/*; : > "$WORK/unit.out"; HS_STATE_DIR=$WORK/rs timeout 120 "$bin" pkg start fetch "$@" </dev/null >"$WORK/rs.out" 2>&1; }
both() { py_fetch "$@"; rs_fetch "$@"; }
left() {   # left <side>
  (cd "$WORK/$1/packages" 2>/dev/null || exit 0
   for f in index/*/unfetchable.json; do   # the same data, written with other spacing
     [ -f "$f" ] && printf '%s %s\n' "$f" "$(python3 -I -c 'import json,sys; print(json.dumps(json.load(open(sys.argv[1]))))' "$f")"; done
   for f in index/*/live/index.json index/*/live/index.json.sig index/*/serial; do
     [ -f "$f" ] && printf '%s %s\n' "$f" "$(sha256sum < "$f" | cut -c1-16)"; done
   ls -d index/*/.new index/*/.old 2>/dev/null
   for c in repos/*; do [ -d "$c" ] && printf '%s %s\n' "$c" "$(git -C "$c" cat-file --batch-all-objects --batch-check='%(objectname)' | sort | sha256sum | cut -c1-16)"; done)
}
same() { check_eq "$1" "$(left sh)" "$(left rs)"; }
said() { grep -rF -- "$1" "$HS_JOBS_DIR" "$WORK/unit.out" "$WORK/rs.out" >/dev/null 2>&1; }   # the steps and the end of the job
check_said() { check_eq "$1" yes "$(said "$2" && echo yes || cat "$WORK/rs.out" "$WORK/unit.out" "$HS_JOBS_DIR"/* 2>/dev/null)"; }

echo "-- a first fetch"
publish 2 "$one"; both
check_eq "it answers with a job" "status	started" "$(head -n 1 "$WORK/rs.out")"
check_eq "the index is kept" "2" "$(cut -d' ' -f1 "$WORK/rs/packages/index/official/serial")"
same "the same index, floor and clone"
check_said "the job says what it fetched" "official: serial-2"

echo "-- a newer index that names a commit that cannot be had"
publish 3 "$gone"; both
same "the same list of what is missing"
check_said "the job warns" "files is not available"

echo "-- an older index"
publish 1 "$one"; both
same "the kept index stays"
check_said "it is refused as a rollback" "serial 1 is below the one already seen (3)"

echo "-- the same serial with other content"
publish 3 "$one"; both
same "the kept index stays"
check_said "it is refused" "serial 3 was already used for a different index"

echo "-- a signature by another key"
publish 4 "$one" 2099-12-20T00:00:00Z bad; both
same "the kept index stays"
check_said "it is refused" "the index is refused"

echo "-- the floor outlives the kept pair"
publish 2 "$one"
for side in sh rs; do rm -rf "$WORK/$side/packages/index/official/live"; done
both
same "nothing is accepted"
check_said "it is refused" "serial 2 is below the one already seen (3)"

echo "-- a damaged floor with nothing kept"
for side in sh rs; do echo junk > "$WORK/$side/packages/index/official/serial"; done
both
same "nothing is accepted"
check_said "it says how to go on" "the serial floor file"

echo "-- an expired index is used with a warning"
for side in sh rs; do rm -f "$WORK/$side/packages/index/official/serial"; done
publish 5 "$one" 2026-02-01T00:00:00Z; both
same "the same index"
check_said "the job warns" "expired on 2026-02-01T00:00:00Z"

echo "-- a repository of release tags, signed and unsigned"
T=$WORK/tags; mkdir -p "$T"
git -C "$T" init -q . && git -C "$T" config user.email t@t && git -C "$T" config user.name t && git -C "$T" config commit.gpgsign false
printf '[package.other]\nversion = "1.0.0"\nkind = "recipe"\npath = "recipes/other"\nrequires_core = ">=1"\n' > "$T/index.toml"
git -C "$T" add -A && git -C "$T" commit -q -m one
git -C "$T" -c gpg.format=ssh -c user.signingkey="$WORK/good" tag -s -m v1 v1.0.0
git -C "$T" tag -a -m v2 v1.1.0
for side in sh rs; do
  mkdir -p "$WORK/$side/packages/keys"
  printf 't@t namespaces="git" %s\n' "$(cut -d' ' -f1,2 "$WORK/good.pub")" > "$WORK/$side/packages/keys/mine.signers"
  printf '[[repo]]\nname = "mine"\nurl = "%s"\n\n[[repo]]\nname = "open"\nurl = "%s"\nunsigned = true\n' "$T" "$T" > "$WORK/$side/packages/repos.toml"
done
both mine
check_said "the newest signed tag counts" "mine: v1.0.0"
both open
check_said "an unsigned one takes the newest tag" "open: v1.1.0"
same "the same clones"

echo "-- a repository that cannot be reached does not stop the others"
for side in sh rs; do printf '[[repo]]\nname = "nowhere"\nurl = "%s"\nunsigned = true\n' "$WORK/nothing" >> "$WORK/$side/packages/repos.toml"; done
publish 6 "$one"; both
same "the others are fetched"
check_said "the job says which failed" "nowhere: git clone:"

echo "-- what is refused before a job"
rs_fetch nothere
check_eq "an unknown repository" "status	refused
reason	There is no repository nothere.
code	pkg.repo-unknown" "$(cat "$WORK/rs.out")"

finish

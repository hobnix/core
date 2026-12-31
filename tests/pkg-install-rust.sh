#!/usr/bin/env bash
# hs pkg install and update <name> of an index package: the Rust operations (`hobnix pkg start install|update`, hobnix_core::ops "pkg install" and
# "pkg update") and `pkg.py install|update` (python) on the same signed index, each in its own state folder. What is left on disk must be the same: current/, previous/, installed.toml and the
# events file. Also compared: the lines of a refusal's code. The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; else skipped (77).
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

# the clone and two releases of one package (the second adds a file and takes away the events)
R=$WORK/clone; mkdir -p "$R/recipes/files"
git -C "$R" init -q . && git -C "$R" config user.email t@t && git -C "$R" config user.name t && git -C "$R" config commit.gpgsign false
printf '#!/usr/bin/env bash\n# recipe: files\n# kind: generic\n# needs: -\n# uses: -\necho ok\n' > "$R/recipes/files/run.sh"; chmod +x "$R/recipes/files/run.sh"
printf 'name = "files"\nversion = "1.0.0"\nkind = "recipe"\nrequires_core = ">=1"\n\n[[events]]\nkind = "done"\nlevel = "info"\npayload = ["a", "b"]\nlabel = "Done"\nmeaning = "It is done"\n' > "$R/recipes/files/package.toml"
git -C "$R" add -A && git -C "$R" commit -q -m one; one=$(git -C "$R" rev-parse HEAD)
tree_of() { python3 -I -c 'import sys; sys.path.insert(0, sys.argv[1]); import pkg_index; print(pkg_index.tree_hash(sys.argv[2]))' "$root/scripts/lib" "$R/recipes/files"; }
tree_one=$(tree_of)
printf 'name = "files"\nversion = "1.1.0"\nkind = "recipe"\nrequires_core = ">=1"\n' > "$R/recipes/files/package.toml"; echo more > "$R/recipes/files/extra"
git -C "$R" add -A && git -C "$R" commit -q -m two; two=$(git -C "$R" rev-parse HEAD)
tree_two=$(tree_of)
printf 'name = "files"\nversion = "1.2.0"\nkind = "recipe"\nrequires_core = ">=1"\npermissions = ["devices:gpu"]\n' > "$R/recipes/files/package.toml"
git -C "$R" add -A && git -C "$R" commit -q -m three; three=$(git -C "$R" rev-parse HEAD)
tree_three=$(tree_of)

publish() {   # publish <side> <serial> <version> <commit> <tree>
  local live=$WORK/$1/packages/index/official/live; mkdir -p "$live"
  printf '{"format":1,"serial":%s,"generated":"2026-12-01T00:00:00Z","expires":"2099-12-20T00:00:00Z","repo":"official","packages":{"files":{"kind":"recipe","version":"%s","commit":"%s","tree":"%s","tag":"v%s","requires_core":">=1","path":"recipes/files","yanked":false,"core":false,"needs":[],"meta":{"title":"T"}}}}' \
    "$2" "$3" "$4" "$5" "$3" > "$live/index.json"
  rm -f "$live/index.json.sig"; ssh-keygen -q -Y sign -f "$WORK/good" -n hobnix-index "$live/index.json" 2>/dev/null
}
for side in sh rs; do mkdir -p "$WORK/$side/packages/repos"; cp -r "$R" "$WORK/$side/packages/repos/official"; done

# systemd-run: the unit runs at once with the settings of the test; systemctl says nothing is active
cat > "$WORK/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
extra=()
while [ $# -gt 0 ]; do case "$1" in
  --setenv=*) extra+=("${1#--setenv=}") ;;
  --) shift; break ;; esac; shift; done
env "${extra[@]}" "HS_STATE_DIR=$WORK/rs" "HS_PKG_EVENTS_DIR=$WORK/rs/pkg-events" "HS_PACKAGES_ROOT=$WORK/tree" "HS_SCRIPTS=$HS_SCRIPTS" \
  "HS_SETTINGS_DIR=$WORK/settings" "HS_ILOCK_DIR=$WORK/locks" "HS_LOCK=$WORK/bulk.lock" "HS_LOCK_ADMIN=$WORK/bulk.admin" "$@" >/dev/null 2>"$WORK/unit.err" || true
FAKE
printf '#!/usr/bin/env bash\nexit 3\n' > "$WORK/bin/systemctl"
sed -i "s#\$WORK#$WORK#g; s#\$HS_SCRIPTS#$HS_SCRIPTS#g" "$WORK"/bin/systemd-run
chmod +x "$WORK"/bin/*
export PATH=$WORK/bin:$PATH

py_install() { HS_STATE_DIR=$WORK/sh HS_PKG_EVENTS_DIR=$WORK/sh/pkg-events timeout 120 python3 -I "$root/scripts/pkg.py" install files </dev/null >"$WORK/sh.out" 2>&1; }
rs_install() { HS_STATE_DIR=$WORK/rs HS_PKG_EVENTS_DIR=$WORK/rs/pkg-events timeout 120 "$bin" pkg start install files </dev/null >"$WORK/rs.out" 2>&1; }
left() {   # left <side>: every file and its mode below current/ and previous/, then installed.toml and the events
  (cd "$WORK/$1" && { [ ! -d packages/current ] || find packages/current packages/previous -type f -o -type d 2>/dev/null | sort | while read -r f; do
     printf '%s %s %s\n' "$f" "$(stat -c %a "$f")" "$([ -f "$f" ] && sha256sum < "$f" | cut -c1-16)"; done; } 2>/dev/null | sed '/entry\.json/s/ [0-9a-f]*$//'
   cat packages/installed.toml 2>/dev/null; echo "-- events"; cat pkg-events/files.tsv 2>/dev/null)
}
same() {   # same <what>
  local a b; a=$(left sh); b=$(left rs)
  check_eq "$1" "$a" "$b"
}

echo "-- a first install"
for side in sh rs; do publish "$side" 1 1.0.0 "$one" "$tree_one"; done
py_install || fail "the script installs: $(cat "$WORK/sh.out")"
rs_install || fail "the program starts: $(cat "$WORK/rs.out") $(cat "$WORK/unit.err" 2>/dev/null)"
check_eq "it answers with a job" "status	started" "$(head -n 1 "$WORK/rs.out")"
check_eq "the package is there" "recipes" "$([ -f "$WORK/rs/packages/current/files/package.toml" ] && echo recipes)"
same "the same files, record and events"

echo "-- an update of the release"
for side in sh rs; do publish "$side" 2 1.1.0 "$two" "$tree_two"; done
py_install || fail "the script installs: $(cat "$WORK/sh.out")"
rs_install || fail "the program starts: $(cat "$WORK/rs.out") $(cat "$WORK/unit.err" 2>/dev/null)"
same "the old copy is kept, the events are gone"

echo "-- a tree hash that does not match"
for side in sh rs; do publish "$side" 3 1.1.0 "$two" "sha256:$(printf '0%.0s' {1..64})"; done
py_install && fail "the script refuses" || pass "the script refuses"
rs_install
check_eq "the job did not install" "" "$([ -e "$WORK/rs/packages/current/.new-files" ] && echo left)"
same "nothing changed"

echo "-- pkg update with a new permission"
for side in sh rs; do publish "$side" 4 1.2.0 "$three" "$tree_three"; done
HS_STATE_DIR=$WORK/rs "$bin" pkg plan update files >"$WORK/rs.out" 2>"$WORK/rs.err"
check_eq "the plan asks for the name" "confirm_name	files" "$(grep '^confirm_name' "$WORK/rs.out")"
check_eq "and names the permission" "danger	new permission: devices:gpu" "$(grep '^danger' "$WORK/rs.out")"
check_eq "and shows the changed file" "yes" "$(grep -q '^diff.*recipes/files/package.toml' "$WORK/rs.out" && echo yes)"
before=$(left rs)
HS_STATE_DIR=$WORK/rs "$bin" pkg start update files --yes </dev/null >"$WORK/rs.out" 2>/dev/null
check_eq "--yes is not enough" "status	refused" "$(head -n 1 "$WORK/rs.out")"
check_eq "nothing was installed" "$before" "$(left rs)"
HS_STATE_DIR=$WORK/sh HS_PKG_EVENTS_DIR=$WORK/sh/pkg-events timeout 120 python3 -I "$root/scripts/pkg.py" update files --yes --accept-permissions </dev/null >"$WORK/sh.out" 2>&1 || fail "the script updates: $(cat "$WORK/sh.out")"
HS_STATE_DIR=$WORK/rs HS_PKG_EVENTS_DIR=$WORK/rs/pkg-events timeout 120 "$bin" pkg start update files --confirm files </dev/null >"$WORK/rs.out" 2>&1
check_eq "with the name it starts" "status	started" "$(head -n 1 "$WORK/rs.out")"
check_eq "version 1.2.0 is there" "version = \"1.2.0\"" "$(grep ^version "$WORK/rs/packages/current/files/package.toml")"
same "the same files, record and events after the update"
HS_STATE_DIR=$WORK/rs "$bin" pkg plan update files >"$WORK/rs.out" 2>/dev/null
check_eq "then it is up to date" "code	pkg.up-to-date" "$(grep '^code' "$WORK/rs.out")"

echo "-- another repository"
sed -i 's/^repo = "official"$/repo = "mine"/' "$WORK/sh/packages/installed.toml" "$WORK/rs/packages/installed.toml"
for side in sh rs; do publish "$side" 5 1.2.0 "$three" "$tree_three"; done
HS_STATE_DIR=$WORK/rs "$bin" pkg plan install files >"$WORK/rs.out" 2>/dev/null
check_eq "refused with its code" "code	pkg.other-repo" "$(grep '^code' "$WORK/rs.out")"
finish

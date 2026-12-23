#!/usr/bin/env bash
# hs sys pkg market: the Rust operation (hobnix_core::ops "pkg market", `hobnix pkg --market`) and `pkg.sh --market` (python) side by side, on the same
# signed indexes (made here with a throwaway key), copies in current/, unfetchable.json and installed.toml. The contract of the row is stdout and the exit
# code: both must be the same, byte for byte. A repository that does not verify lists nothing in both.
# Not compared: the text on stderr; a field that is no text (python prints the lines before it, the program none; only the code is compared); repositories
# of release tags (pkg-available-rust.sh compares their catalog); an installed.toml whose repo or version is a list or a table (python prints its repr, the
# program stops with code 1).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77).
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
unset HOBNIX_LOG HS_CALLER HS_UNIT HS_NIXOS_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts HS_SETTINGS_DIR=$WORK/settings
pk=$HS_STATE_DIR/packages
mkdir -p "$pk" "$HS_PACKAGES_ROOT/config/trusted-keys" "$HS_SETTINGS_DIR"
ssh-keygen -q -t ed25519 -N '' -f "$WORK/good" -C ci >/dev/null
ssh-keygen -q -t ed25519 -N '' -f "$WORK/evil" -C ci >/dev/null
signers() {   # signers <file> <key> <namespaces>
  printf 'ci@test namespaces="%s" %s\n' "$3" "$(cut -d' ' -f1,2 "$2.pub")" > "$1"
}
signers "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers" "$WORK/good" hobnix-index

answer() {   # answer <tool>: stdout, then the exit code
  if [ "$1" = bash ]; then bash "$root/scripts/pkg.sh" --market 2>/dev/null </dev/null; else "$bin" pkg --market 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust)"; }
write() { printf '%b' "$2" > "$1"; }
commit=$(printf 'a%.0s' $(seq 1 40)); tree=sha256:$(printf 'b%.0s' $(seq 1 64))

entry() {   # entry <version> [yanked] [kind]
  printf '{"kind":"%s","version":"%s","commit":"%s","tree":"%s","requires_core":">=1","path":"recipes/x","yanked":%s,"core":false,"needs":[],"meta":{"title":"T"}}' \
    "${3:-recipe}" "$1" "$commit" "$tree" "${2:-false}"
}
index() {   # index <file> <repo> <name:entry>...: an index document
  local file=$1 repo=$2 body="" first=1; shift 2
  for e in "$@"; do [ $first = 1 ] || body+=,; first=0; body+="\"${e%%:*}\":${e#*:}"; done
  printf '{"format":1,"serial":3,"generated":"2026-12-01T00:00:00Z","expires":"2026-12-20T00:00:00Z","repo":"%s","packages":{%s}}' "$repo" "$body" > "$file"
}
sign() {   # sign <file> <key> [namespace]
  rm -f "$1.sig"; ssh-keygen -q -Y sign -f "$2" -n "${3:-hobnix-index}" "$1" 2>/dev/null
}
live=$pk/index/official/live
publish() {   # publish <repo> <folder> <key> <name:entry>...
  local repo=$1 dir=$2 key=$3; shift 3
  mkdir -p "$dir"; index "$dir/index.json" "$repo" "$@"; sign "$dir/index.json" "$key"
}
write "$HS_PACKAGES_ROOT/config/package-repos.toml" '[[repo]]\nname = "official"\nurl = "https://x/official"\nindex = "https://x/index.json"\n'
cur=$pk/current
inst() {   # inst <name> [version] [repo]
  printf '[package.%s]\n' "$1"; [ -z "${2:-}" ] || printf 'version = "%s"\n' "$2"; [ -z "${3:-}" ] || printf 'repo = "%s"\n' "$3"; echo
}
level() {   # level <version> <requires_core> [extra json] [yanked] [title]
  printf '{"kind":"recipe","version":"%s","commit":"%s","tree":"%s","requires_core":"%s","path":"recipes/x","yanked":%s,"core":false,"needs":[],"audience":"generic","meta":{"title":"%s"}%s}' \
    "$1" "$commit" "$tree" "$2" "${4:-false}" "${5-T}" "${3:-}"
}
copy() {   # copy <name> [package.toml text]
  mkdir -p "$cur/$1"; printf '%b' "${2:-name = \"$1\"\nversion = \"1.0.0\"\nkind = \"recipe\"\n}" > "$cur/$1/package.toml"
}

echo "-- no repository has been fetched"
same "nothing: no index, no copy"
echo "-- states"
publish official "$live" "$WORK/good" \
  "newpkg:$(level 1.0.0 '>=1')" "cur:$(level 1.0.0 '>=1')" "upd:$(level 1.2.0 '>=1')" "newer:$(level 1.0.0 '>=1')" "old10:$(level 1.10.0 '>=1')" \
  "wait:$(level 5.0.0 '>=99')" "waitupd:$(level 5.0.0 '>=99')" "range:$(level 4.0.0 '>=1' ',"requires_core_max":5')" "gone:$(level 2.0.0 '>=1' '' true)" \
  "goneinst:$(level 2.0.0 '>=1' '' true)" "tabbed:$(level 1.0.0 '>=1' '' false 'a\tb')" "nottitled:$(level 1.0.0 '>=1' '' false '')" "beyond:$(level 9.0.0 '>=1')" \
  "foreign:$(level 1.0.0 '>=1')" "nocopy:$(level 1.0.0 '>=1')"
{ inst cur 1.0.0 official; inst upd 1.0.0 official; inst newer 2.0.0 official; inst old10 1.9.0 official; inst waitupd 1.0.0 official
  inst range 3.0.0 official; inst goneinst 1.0.0 official; inst beyond 1.0.0 official; inst foreign 1.0.0 elsewhere; inst nocopy 1.0.0 official
  inst lost 0.5.0 official; inst filed 0.1.0; inst noversion; } > "$pk/installed.toml"
for n in cur upd newer old10 waitupd range goneinst foreign lost; do copy "$n"; done
copy beyond 'name = "beyond"\nversion = "1.0.0"\nkind = "recipe"\nrequires_core = ">=1"\nrequires_core_max = 5\n'
same "new, current, update (numeric order), a newer copy, waits, an update that waits, range, a withdrawn release (hidden, shown when installed), a copy that is not the repository's, a copy that is gone"
mkdir -p "$cur/.hidden"; : > "$cur/afile"
same "a hidden entry is not an orphan, a file is"
printf '{"upd":["%s","no such commit"],"newpkg":["ffff","x"]}' "$commit" > "$pk/index/official/unfetchable.json"
same "a commit that could not be fetched: hidden when not installed, current with the reason when installed; another commit is no match"
rm -f "$pk/index/official/unfetchable.json"
echo "-- a repository that does not verify"
sign "$live/index.json" "$WORK/evil"
same "an index signed by a key that is not trusted lists nothing: every copy is an orphan"
sign "$live/index.json" "$WORK/good"
echo "-- no record"
rm -f "$pk/installed.toml"
same "no installed.toml"
finish

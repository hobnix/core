#!/usr/bin/env bash
# hs sys pkg history <name>: the Rust operation (hobnix_core::ops "pkg history", `hobnix pkg --history`) and `pkg.sh --history` (python) side by side, on
# the same signed indexes. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared: the text on stderr; repositories of release tags (they keep no history; a unit of pkg-available-rust.sh compares their catalog).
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
have python3 || { skip "needs python3"; finish; exit 0; }
unset HOBNIX_LOG HS_CALLER HS_UNIT HS_NIXOS_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts HS_SETTINGS_DIR=$WORK/settings
pk=$HS_STATE_DIR/packages
mkdir -p "$pk" "$HS_PACKAGES_ROOT/config/trusted-keys" "$HS_SETTINGS_DIR"
ssh-keygen -q -t ed25519 -N '' -f "$WORK/good" -C ci >/dev/null
signers() {   # signers <file> <key> <namespaces>
  printf 'ci@test namespaces="%s" %s\n' "$3" "$(cut -d' ' -f1,2 "$2.pub")" > "$1"
}
signers "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers" "$WORK/good" hobnix-index
printf '[[repo]]\nname = "official"\nurl = "https://x/official"\nindex = "https://x/index.json"\n' > "$HS_PACKAGES_ROOT/config/package-repos.toml"
commit=$(printf 'a%.0s' $(seq 1 40)); tree=sha256:$(printf 'b%.0s' $(seq 1 64))
row() {   # row <version> [extra json] [requires_core] [path] [yanked]
  printf '{"version":"%s","date":"2026-10-01T00:00:00Z","commit":"%s","tree":"%s","requires_core":"%s","path":"%s","yanked":%s%s}' \
    "$1" "$commit" "$tree" "${3:->=1}" "${4:-recipes/x}" "${5:-false}" "${2:-}"
}
entry() {   # entry <version> [extra json] [meta json] [yanked]
  printf '{"kind":"recipe","version":"%s","commit":"%s","tree":"%s","requires_core":">=1","path":"recipes/x","yanked":%s,"core":false,"needs":[],"meta":{"title":"T"%s}%s}' \
    "$1" "$commit" "$tree" "${4:-false}" "${3:-}" "${2:-}"
}
publish() {   # publish <repo> <name:entry>...
  local repo=$1 body="" first=1 e live=$pk/index/$1/live; shift
  for e in "$@"; do [ $first = 1 ] || body+=,; first=0; body+="\"${e%%:*}\":${e#*:}"; done
  mkdir -p "$live"
  printf '{"format":1,"serial":3,"generated":"2026-12-01T00:00:00Z","expires":"2026-12-20T00:00:00Z","repo":"%s","packages":{%s}}' "$repo" "$body" > "$live/index.json"
  rm -f "$live/index.json.sig"; ssh-keygen -q -Y sign -f "$WORK/good" -n hobnix-index "$live/index.json" 2>/dev/null
}
answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then bash "$root/scripts/pkg.sh" --history "$@" 2>/dev/null </dev/null; else "$bin" pkg --history "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash "${@:2}")" "$(answer rust "${@:2}")"; }

echo "-- nothing fetched yet"
same "no index: refused" a
echo "-- one repository"
long=$(printf 'x%.0s' $(seq 1 600))
rows="$(row 1.2.0 ',"changes":"two\\n lines\\there"'),$(row 1.10.0 '' '>=1' recipes/x true),$(row 1.2.0),$(row 1.0.0 ",\"changes\":\"$long\""),$(row 1.1.0 '' '>=1' recipes/y),$(row 3.0.0)"
rows+=",$(row 0.9.0 ',"requires_core_max":0' '>=5'),$(row 0.8.0 ',"requires_core_max":9' '>=5'),$(row 0.7.0 ',"yanked_reason":" broke  it "' '>=1' recipes/x true),7,$(row 01.0.0)"
many=$(for n in $(seq 0 14); do printf '%s,' "$(row "1.0.$n")"; done)
publish official "a:$(entry 2.0.0 ",\"date\":\"2026-11-01T00:00:00Z\",\"versions\":[$rows]" ',"changes":"  new\\u001cthing  "')" \
  "b:$(entry 2.0.0 ',"date":"yesterday","versions":"none","yanked_reason":"bad\\ttab"' '' true)" "c:$(entry 2.0.0 ",\"versions\":[${many%,}]")" "d:$(entry 1.0.0)" "e:$(entry 1.0.0 '' ",\"changes\":\"$long\"")"
same "older rows: order, one per version, what is not well formed left out, texts on one line, a longer text left out" a
check_eq "and the rows are there" "1.10.0 1.2.0 0.8.0 0.7.0" "$(answer rust a | awk -F'\t' '$4 == "older" { print $2 }' | paste -sd' ')"
same "a withdrawn current version, a day in the wrong shape, versions that are no list" b
same "at most ten older versions" c
check_eq "ten of them" 10 "$(answer rust c | grep -c older)"
same "no history in the entry" d
same "a long text of the current version is cut" e
check_eq "at 500 characters" 500 "$(answer rust e | awk -F'\t' '$4 == "current" { print length($7) }')"
same "no such package" nothing
same "the named repository" a --repo official
same "a repository that does not have it" a --repo team
same "an empty repository name is none" a --repo ""
same "--repo without a value" a --repo
same "no name"
printf '{"a":["%s","the server said no"]}' "$commit" > "$pk/index/official/unfetchable.json"
same "a commit that could not be fetched: the history is still shown" a
rm "$pk/index/official/unfetchable.json"
echo "-- two repositories"
printf '[[repo]]\nname = "team"\nurl = "https://x/team"\nindex = "https://x/team.json"\n' > "$pk/repos.toml"
mkdir -p "$pk/keys"; printf 'ci@test namespaces="hobnix-index" %s\n' "$(cut -d' ' -f1,2 "$WORK/good.pub")" > "$pk/keys/team.signers"
publish team "a:$(entry 4.0.0)"
same "a package of both: name one" a
same "one of both" a --repo team
finish

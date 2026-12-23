#!/usr/bin/env bash
# hs sys pkg available: the Rust operation (rust:pkg, hobnix_core::ops "pkg available") and `pkg.sh --available` side by side, on the same signed
# indexes (made here with a throwaway key), release tags of a local git repository and installed.toml. The contract of the row is stdout and
# the exit code: both must be the same, byte for byte. A repository that does not verify offers nothing in both.
# Not compared, because the row does not promise it: the text on stderr; a field of an index entry that is no text (python prints the lines before
# it, the program none; only the code is compared); an entry of a tag repository whose version is a float or a list; the white space of a
# requires_core other than the ASCII one.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NIXOS_DIR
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
  if [ "$1" = bash ]; then bash "$root/scripts/pkg.sh" --available 2>/dev/null </dev/null; else "$bin" pkg --available 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust)"; }
code() { answer "$1" | tail -n 1; }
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

echo "-- nothing fetched yet"
same "no index"
publish official "$live" "$WORK/good" "zoraxy:$(entry 1.2.0)" "arr:$(entry 0.3.0 true)" "ntfy:$(entry 2.0.0 false extension)"
echo "-- a signed index"
same "three packages, one withdrawn"
write "$pk/installed.toml" '[package.zoraxy]\nversion = "1.0.0"\nrepo = "official"\n\n[package.ntfy]\napplied = "x"\n'
same "the applied versions"
rm -f "$pk/installed.toml"

echo "-- an index that does not verify offers nothing"
cp "$live/index.json" "$WORK/keep.json"
sed -i 's/1.2.0/9.9.9/' "$live/index.json"; same "an index changed after it was signed"
cp "$WORK/keep.json" "$live/index.json"; same "and the real one again"
sign "$live/index.json" "$WORK/evil"; same "signed by a key that is not trusted"
sign "$live/index.json" "$WORK/good" other-namespace; same "signed for another namespace"
rm -f "$live/index.json.sig"; same "no signature file"
sign "$live/index.json" "$WORK/good"
signers "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers" "$WORK/good" git
same "the trusted key is a key for tags, not for indexes"
signers "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers" "$WORK/good" hobnix-index
mv "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers" "$WORK/moved"; same "no trusted key file"
mv "$WORK/moved" "$HS_PACKAGES_ROOT/config/trusted-keys/official.allowed_signers"
publish official "$live" "$WORK/good" "zoraxy:$(entry 1.2)"; same "a version that is not semver (schema)"
publish official "$live" "$WORK/good" "zoraxy:$(entry 1.2.0 false game)"; same "a kind that is not known (schema)"
publish other "$live" "$WORK/good" "zoraxy:$(entry 1.2.0)"; same "the index of another repository under this name"
printf 'not json' > "$live/index.json"; sign "$live/index.json" "$WORK/good"; same "a signed file that is no JSON"

echo "-- what a fetch leaves behind"
publish official "$live" "$WORK/good" "zoraxy:$(entry 1.2.0)" "arr:$(entry 0.3.0)"
printf '{"arr":["%s","no such commit"]}' "$commit" > "$pk/index/official/unfetchable.json"
same "a package whose commit could not be fetched is not offered"
printf '{"arr":["%s","x"]}' "$(printf 'c%.0s' $(seq 1 40))" > "$pk/index/official/unfetchable.json"
same "an unfetchable row of another commit hides nothing"
printf 'not json' > "$pk/index/official/unfetchable.json"; same "an unfetchable file that is no JSON"
rm -f "$pk/index/official/unfetchable.json"
mv "$live" "$pk/index/official/.old"; same "after a crash in the swap the kept old pair is read"
mv "$pk/index/official/.old" "$live"

echo "-- two repositories"
mkdir -p "$pk/keys"; signers "$pk/keys/team.signers" "$WORK/evil" hobnix-index
write "$pk/repos.toml" '[[repo]]\nname = "team"\nurl = "/srv/team"\nindex = "/srv/team/index.json"\n'
publish team "$pk/index/team/live" "$WORK/evil" "zoraxy:$(entry 1.5.0)" "extra:$(entry 0.1.0)"
same "an added repository with its own key; the package of both is listed by repository order"
publish team "$pk/index/team/live" "$WORK/good" "extra:$(entry 0.1.0)"
same "the added repository is signed by a key its file does not name: it offers nothing, the other is unharmed"

echo "-- a repository of release tags"
R=$WORK/team-git; mkdir -p "$R"
git -C "$R" init -q . && git -C "$R" config user.email t@t && git -C "$R" config user.name t && git -C "$R" config commit.gpgsign false
tag() {   # tag <name> <version-in-index> <key or ->
  printf '[package.demo]\nkind = "recipe"\nversion = "%s"\n' "$2" > "$R/index.toml"
  git -C "$R" add index.toml && git -C "$R" commit -q -m "$1"
  if [ "$3" = - ]; then git -C "$R" tag "$1"
  else git -C "$R" -c gpg.format=ssh -c user.signingkey="$3" tag -s -m "$1" "$1"; fi
}
tag v1.0.0 1.0.0 "$WORK/good"
tag v1.1.0 1.1.0 "$WORK/evil"
tag v1.2.0-beta.1 1.2.0 "$WORK/good"
rm -rf "$pk/index/team"; mkdir -p "$pk/repos"; cp -R "$R" "$pk/repos/team"
write "$pk/repos.toml" '[[repo]]\nname = "team"\nurl = "/srv/team"\n'
signers "$pk/keys/team.signers" "$WORK/good" git
same "the newest tag the trusted key signed (the tag of another key is passed over, the beta is not offered)"
printf 'beta\n' > "$HS_SETTINGS_DIR/updateChannel"
same "on the beta channel the beta tag counts"
rm -f "$HS_SETTINGS_DIR/updateChannel"
signers "$pk/keys/team.signers" "$WORK/evil" git
same "a key that signed only the middle tag"
signers "$pk/keys/team.signers" "$WORK/good" git; rm "$pk/keys/team.signers"
same "no key file"
write "$pk/repos.toml" '[[repo]]\nname = "team"\nurl = "/srv/team"\nunsigned = true\n'
same "an unsigned repository takes its newest tag"
rm -rf "$pk/repos/team"; same "no clone"
finish

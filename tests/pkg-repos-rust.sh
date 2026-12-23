#!/usr/bin/env bash
# hs sys pkg repos: the Rust operation (rust:pkg, hobnix_core::ops "pkg repos") and `pkg.sh --repos` side by side, on the same
# config/package-repos.toml and the same repos.toml of the state folder. The contract of the row is stdout and the exit code: both must be
# the same, byte for byte.
# Not compared, because the row does not promise it:
#   - the text on stderr (python prints a traceback, the program a sentence with "hobnix: " before it);
#   - a row whose name or url is not text: python prints the rows before it and stops, the program prints none (only the code is compared);
#   - a file that is not UTF-8.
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
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NIXOS_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts
mkdir -p "$HS_STATE_DIR/packages" "$HS_PACKAGES_ROOT/config"
defaults=$HS_PACKAGES_ROOT/config/package-repos.toml
added=$HS_STATE_DIR/packages/repos.toml

answer() {   # answer <tool>: stdout, then the exit code
  if [ "$1" = bash ]; then bash "$root/scripts/pkg.sh" --repos 2>/dev/null </dev/null; else "$bin" pkg --repos 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { check_eq "$1" "$(answer bash)" "$(answer rust)"; }
code() { answer "$1" | tail -n 1; }
write() { printf '%b' "$2" > "$1"; }

echo "-- nothing is there"
same "no files"
write "$defaults" ''
same "an empty default file"

echo "-- the defaults and the added ones"
write "$defaults" '# a comment\n[[repo]]\nname = "official"\nurl = "https://github.com/hobnix/official"\nindex = "https://x/index.json"\nreplaces = ["recipes"]\n'
same "the default repository"
write "$added" '[[repo]]\nname = "mine"\nurl = "/srv/mine"\nunsigned = true\n\n[[repo]]\nname = "team"\nurl = "git@host:team.git"\nindex = "https://t/index.json"\n'
same "added: one unsigned, one with an index"
write "$added" '[[repo]]\nname = "official"\nurl = "/other"\n'
same "an added row with the name of a default one takes its place and its content"
write "$added" '[[repo]]\nname = "a"\nurl = "u1"\n\n[[repo]]\nname = "b"\nurl = "u2"\n\n[[repo]]\nname = "a"\nurl = "u3"\nunsigned = true\n'
same "a name twice in the added file: first place, last row"
write "$added" '[[repo]]\nname = "z"\nurl = "u"\nunsigned = false\n\n[[repo]]\nname = "y"\nurl = "u"\nunsigned = 0\n\n[[repo]]\nname = "x"\nurl = "u"\nunsigned = 1\n\n[[repo]]\nname = "w"\nurl = "u"\nunsigned = ""\n\n[[repo]]\nname = "v"\nurl = "u"\nunsigned = "false"\n'
same "what counts as unsigned: false and 0 and an empty text do not, 1 and any text do"
write "$added" '[[repo]]\nname = "d"\nurl = "u"\ndefault = true\n'
same "a key named default in the file does not make a repository a default one"

echo "-- files that do not read"
write "$added" '[[repo\n'
same "an added file that does not parse is no repository"
write "$added" ''
rm -f "$added"
write "$defaults" '[[repo\n'
same "a default file that does not parse stops"
write "$defaults" '[[repo]]\nurl = "u"\n'
same "a default row without a name stops"
write "$defaults" '[[repo]]\nname = "n"\n'
same "a default row without an address stops"
write "$defaults" 'repo = 3\n'
check_eq "a repo key that is no list stops with the same code" "$(code bash)" "$(code rust)"
write "$defaults" '[[repo]]\nname = 1\nurl = "u"\n'
check_eq "a name that is no text stops with the same code" "$(code bash)" "$(code rust)"
write "$defaults" '[[repo]]\nname = "ok"\nurl = "u"\n'
write "$added" '[[repo]]\nname = "bad"\nurl = 5\n'
check_eq "an added address that is no text stops with the same code" "$(code bash)" "$(code rust)"
finish

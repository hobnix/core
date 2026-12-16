#!/usr/bin/env bash
# hs sys changes list: the Rust operation (rust:changes, hobnix_core::ops "changes list", the Git and Changelog adapters) and `changes.sh --list`
# (with `rows` of scripts/lib/changelog.py) side by side, on a real checkout with real changelog entries, guides and a stamp of the last rebuild
# made in the test. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# Not compared:
#   - the sentence of a refusal (a bad date, a bad revision, a usage error): the script prints it on standard output with `fail`, the program on
#     standard error; the exit code (1) is compared;
#   - an entry or guide file that is not UTF-8, and a name with digits that are not ASCII (`\d` of Python matches them, the program does not);
#   - the run as the owner of the checkout (see tests/system-updates-rust.sh).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, off Linux or without git, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v git >/dev/null 2>&1 || { echo "  skip  needs git"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3 (the script's reader)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_REPO HS_CHANGELOG_DIR
export HS_LANG=en HS_PLAIN=1 LC_ALL=C PYTHONUTF8=1
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
export HS_STATE_DIR=$WORK/state
mkdir -p "$HS_STATE_DIR"

answer() {   # answer <tool> <words...>: stdout, then the exit code
  local tool=$1; shift
  if [ "$tool" = bash ]; then "$BASH" "$root/scripts/changes.sh" --list "$@" 2>/dev/null </dev/null; else "$bin" changes list "$@" 2>/dev/null </dev/null; fi
  echo "rc=$?"
}
same() { local label=$1; shift; check_eq "$label: $*" "$(answer bash "$@")" "$(answer rust "$@")"; }
same_code() { local label=$1; shift; check_eq "$label: $* (exit code)" "$(answer bash "$@" | tail -n 1)" "$(answer rust "$@" | tail -n 1)"; }
all_ways() {   # all_ways <label>: every way to ask
  same "$1" --all; same "$1" --all --count; same "$1" --since 2026-12-01; same "$1" --since 2026-12-01 --count; same "$1"; same "$1" --count
  same "$1" --count --list; same "$1" --list --count
}
entry() {   # entry <file name> <text>
  printf '%b' "$2" > "$R/docs/changelog/$1"
}
e() { printf 'date = "%s"\ntype = "%s"\ntitle = "%s"\n' "$1" "$2" "$3"; }
G="git -c user.name=t -c user.email=t@t -c commit.gpgsign=false"

echo "-- no checkout"
export HS_REPO=$WORK/none
all_ways "no folder"
R=$WORK/plain; mkdir -p "$R/docs/changelog"; export HS_REPO=$R
entry 2026-12-01-one.toml "$(e 2026-12-01 fix One)"
all_ways "entries, no .git"

echo "-- the rules of an entry"
rm -f "$R"/docs/changelog/*
mkdir -p "$R/docs"
printf '# Operations\n\n## Run a public edge node\n### Caf\xc3\xa9 & Co.: Notes ##  \n####### too deep\n#nospace\n##   Spaced   out\n' > "$R/docs/operations.md"
printf '# Intro\r\n## Windows heading\r\n' > "$R/docs/intro.md"
entry 2026-12-01-valid.toml "$(e 2026-12-01 feature 'A valid entry')"
entry 2026-12-01-zz-second.toml "$(e 2026-12-01 fix 'Second of the day')"
entry 2026-11-30-older.toml "$(e 2026-11-30 change 'Older')"
entry 2026-12-05-security.toml "$(e 2026-12-05 security 'Newest')"
entry 2026-12-01-body.toml "$(e 2026-12-01 fix 'With a body')"'body = "  One.\\n\\nTwo.  "\n'
entry 2026-12-01-docs.toml "$(e 2026-12-01 fix 'With docs')"'docs = "operations#run-a-public-edge-node"\n'
entry 2026-12-01-docs2.toml "$(e 2026-12-01 fix 'Guide only')"'docs = "operations"\n'
entry 2026-12-01-docs3.toml "$(e 2026-12-01 fix 'A heading with letters')"'docs = "operations#café-co-notes"\n'
entry 2026-12-01-docs4.toml "$(e 2026-12-01 fix 'A windows guide')"'docs = "intro#windows-heading"\n'
entry 2026-12-01-docs5.toml "$(e 2026-12-01 fix 'Spaced heading')"'docs = "operations#spaced---out"\n'
entry 2026-12-01-docsnl.toml "$(e 2026-12-01 fix 'Docs with a line break at the end')"'docs = "operations\\n"\n'
entry 2026-12-02-bad-anchor.toml "$(e 2026-12-02 fix 'No such heading')"'docs = "operations#nope"\n'
entry 2026-12-02-bad-guide.toml "$(e 2026-12-02 fix 'No such guide')"'docs = "nothere"\n'
entry 2026-12-02-bad-docs.toml "$(e 2026-12-02 fix 'Bad docs')"'docs = "Operations"\n'
entry 2026-12-02-deep.toml "$(e 2026-12-02 fix 'Too deep')"'docs = "operations#too-deep"\n'
entry 2026-12-02-empty-docs.toml "$(e 2026-12-02 fix 'Empty docs')"'docs = ""\n'
entry 2026-12-02-extra.toml "$(e 2026-12-02 fix 'Extra key')"'extra = "x"\n'
entry 2026-12-02-number.toml "$(e 2026-12-02 fix 'A number')"'body = 5\n'
entry 2026-12-02-tab.toml "$(e 2026-12-02 fix 'A tab')"'body = "a\\tb"\n'
entry 2026-12-02-sep.toml "$(e 2026-12-02 fix 'A separator')"'body = "a\\u2028b"\n'
entry 2026-12-02-nel.toml "$(e 2026-12-02 fix 'A next line')"'body = "a\\u0085b"\n'
entry 2026-12-02-cr.toml "$(e 2026-12-02 fix 'A return')"'body = "a\\rb"\n'
entry 2026-12-02-longbody.toml "$(e 2026-12-02 fix 'Long body')"'body = "'"$(printf 'x%.0s' $(seq 1 1001))"'"\n'
entry 2026-12-02-okbody.toml "$(e 2026-12-02 fix 'Longest body')"'body = "'"$(printf 'x%.0s' $(seq 1 1000))"'"\n'
entry 2026-12-02-longtitle.toml "$(e 2026-12-02 fix "$(printf 't%.0s' $(seq 1 101))")"
entry 2026-12-02-oktitle.toml "$(e 2026-12-02 fix "$(printf 't%.0s' $(seq 1 100))")"
entry 2026-12-02-emptytitle.toml "$(e 2026-12-02 fix '')"
entry 2026-12-02-titletab.toml "$(e 2026-12-02 fix 'a\\tb')"
entry 2026-12-02-titlenl.toml "$(e 2026-12-02 fix 'a\\nb')"
entry 2026-12-02-bad-type.toml "$(e 2026-12-02 bug 'Bad type')"
entry 2026-12-03-date-mismatch.toml "$(e 2026-12-04 fix 'Date and name differ')"
entry 2026-02-30-no-day.toml "$(e 2026-02-30 fix 'No such day')"
entry 2024-02-29-leap.toml "$(e 2024-02-29 fix 'A leap day')"
entry 2026-12-02-missing.toml 'date = "2026-12-02"\ntype = "fix"\n'
entry 2026-12-02-notstring.toml 'date = 2026-12-02\ntype = "fix"\ntitle = "x"\n'
entry 2026-12-02-garbage.toml 'not toml [[['
entry Upper-2026-12-02.toml "$(e 2026-12-02 fix 'Bad name')"
entry 2026-12-02-Upper.toml "$(e 2026-12-02 fix 'Bad slug')"
entry 2026-12-02-.toml "$(e 2026-12-02 fix 'Empty slug')"
entry "2026-12-02-$(printf 's%.0s' $(seq 1 61)).toml" "$(e 2026-12-02 fix 'Longest slug')"
entry "2026-12-02-$(printf 's%.0s' $(seq 1 62)).toml" "$(e 2026-12-02 fix 'Too long a slug')"
entry 2026-12-02-crlf.toml "$(e 2026-12-02 fix 'Windows file')"'body = """a\r\nb"""\n'
printf 'date = "2026-12-02"\r\ntype = "fix"\r\ntitle = "Saved on Windows"\r\n' > "$R/docs/changelog/2026-12-02-win.toml"
entry 2026-12-02-comment.toml '# a comment\n'"$(e 2026-12-02 fix 'With a comment')"
entry README.md 'text'
entry notes.txt 'text'
mkdir -p "$R/docs/changelog/2026-12-02-folder.toml"
all_ways "every rule of an entry"
for d in 2026-12-02 2026-12-06 2024-02-29 0001-01-01 9999-12-31; do same "since $d" --since "$d"; done

echo "-- the words of the call"
for bad in "--since" "--since 2026-02-30" "--since 26-1-1" "--since 2026-13-01" "--since x" "--from" "--from xyz" "--from abc12" "--from ABCDEF1" "--bogus" "extra"; do
  read -ra words <<<"$bad"
  same_code "refused" "${words[@]}"
done
same "an option twice, the last counts" --since 2026-12-01 --since 2026-12-05
same "since beats all" --all --since 2026-12-05
same "both counts" --count --count
check_eq "no word is a usage error" "1" "$("$bin" changes >/dev/null 2>&1; echo $?)"

echo "-- the newest ten"
rm -f "$R"/docs/changelog/*; rm -rf "$R/docs/changelog/2026-12-02-folder.toml"
for i in 01 02 03 04 05 06 07 08 09 10 11 12; do entry "2026-12-$i-n$i.toml" "$(e "2026-12-$i" fix "Entry $i")"; done
check_eq "twelve entries: ten show, no base" "$(answer bash)" "$(answer rust)"

echo "-- a checkout with a stamp"
rm -f "$R"/docs/changelog/*
git -C "$R" init -q -b main
entry 2026-12-01-a.toml "$(e 2026-12-01 fix 'In the first commit')"
entry 2026-12-01-b.toml "$(e 2026-12-01 feature 'Also in the first')"
git -C "$R" add -A; $G -C "$R" commit -q -m one; c1=$(git -C "$R" rev-parse HEAD)
entry 2026-12-03-c.toml "$(e 2026-12-03 fix 'Added in the second')"
entry 2026-12-04-d.toml "$(e 2026-12-04 security 'Also added in the second')"
entry 2026-12-01-b.toml "$(e 2026-12-01 feature 'Changed in the second')"
git -C "$R" add -A; $G -C "$R" commit -q -m two; c2=$(git -C "$R" rev-parse HEAD)
git -C "$R" rm -q docs/changelog/2026-12-01-a.toml; entry 2026-12-05-e.toml "$(e 2026-12-05 change 'Added in the third')"
git -C "$R" add -A; $G -C "$R" commit -q -m three; c3=$(git -C "$R" rev-parse HEAD)
stamp() { printf '%s' "$1" > "$HS_STATE_DIR/last-rebuild-rev"; }
rm -f "$HS_STATE_DIR/last-rebuild-rev"
check_eq "no stamp: the newest" "$(answer bash)" "$(answer rust)"
stamp "rev=$c3\nprev=$c1\n"
stamp "$(printf 'rev=%s\nprev=%s\ndirty=0\n' "$c3" "$c1")"
all_ways "prev=first, rev=third"
stamp "$(printf 'rev=%s\nprev=%s\n' "$c2" "$c1")"
same "the stamp says the second commit is running"
stamp "$(printf 'rev=%s\nprev=%s\n' "$c3" "$c2")"
same "from the second to the third"
stamp "$(printf 'rev=%s\nprev=%s\n' "$c3" "$c3")"
same "prev is the end: nothing new"
stamp "$(printf 'rev=%s\nprev=%s\n' "$c1" "$c3")"
same "prev after rev: the other way round"
stamp "$(printf 'rev=%s\nprev=\n' "$c3")"
same "an empty prev: the newest"
stamp "$(printf 'rev=nothex\nprev=%s\n' "$c1")"
same "rev is no commit: HEAD is the end"
stamp "$(printf 'rev=%s\nprev=0123456789abcdef\n' "$c3")"
same "prev is not in the checkout: the newest"
stamp "$(printf 'prev=%s\n' "$c1")"
same "no rev in the stamp"
stamp "$(printf 'rev=%s\nprev=%s\n' "$c2" "$c1")"
same "--from beats the stamp for the base" --from "${c1:0:7}"
same "--from a long hash" --from "$c1"
same "--from the head" --from "$c3"
same "--from an unknown commit" --from 0123456
same "--from and --count" --from "${c1:0:12}" --count
stamp "$(printf 'rev=%s\nprev=%s\n' "$c3" "$c1")"
echo "ordinary text" > "$R/docs/changelog/README.md"
same "a file that is not an entry"

echo "-- a linked checkout and no git"
git -C "$R" worktree add -q -b linked "$WORK/linked" "$c2" 2>/dev/null
export HS_REPO=$WORK/linked; mkdir -p "$HS_REPO/docs/changelog"
same "a linked checkout (.git is a file)" --all
export HS_REPO=$R
mkdir -p "$WORK/bin"
for tool in stat id dirname cat sed tr awk sort tail head grep cut mkdir date python3 basename; do ln -sf "$(command -v $tool)" "$WORK/bin/$tool" 2>/dev/null || true; done
check_eq "no git program" "$(PATH=$WORK/bin answer bash)" "$(PATH=$WORK/bin answer rust)"
check_eq "no git program, --all" "$(PATH=$WORK/bin answer bash --all)" "$(PATH=$WORK/bin answer rust --all)"
finish

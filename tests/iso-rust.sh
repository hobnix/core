#!/usr/bin/env bash
# hs sys iso list and hs sys iso dir: the Rust operations (rust:iso, hobnix_core::ops "iso list" and "iso dir") and scripts/iso.sh --list and
# --dir side by side, over the same library folder and the same pretended Incus (HS_INCUS). The contract of the rows is stdout and the exit
# code: both must be the same, byte for byte (LC_ALL=C, so the glob of the shell sorts by bytes).
# Not compared, because the script differs or the row does not promise it:
#   - text that is not UTF-8 in a meta file (the program shows U+FFFD);
#   - a file name with a newline (the script splits it into two names);
#   - a machine without jq (the script then says no instance uses an image; the program does not need jq);
#   - a library that cannot be read (-r is true for root).
# Compared although the script looks like it has a bug (the characterization records it): a key the meta file does not have prints an empty
# field (sed gets no line), a key with an empty value prints - (verified: no); a size is the one of a link itself.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v jq >/dev/null 2>&1 || { echo "  skip  needs jq (the script uses it)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
LIB=$WORK/iso; mkdir -p "$LIB"
SETTINGS=$WORK/settings; mkdir -p "$SETTINGS"
export HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$SETTINGS HS_ISO_DIR=$LIB

# a pretended incus: `incus query /1.0/instances?recursion=2` prints $WORK/incus.json, or fails when the file is missing
INCUS=$WORK/incus; cat > "$INCUS" <<SH
#!/usr/bin/env bash
[ "\$1" = query ] || exit 2
cat "$WORK/incus.json" 2>/dev/null || exit 1
SH
chmod +x "$INCUS"; export HS_INCUS=$INCUS

answer() {   # answer <side> <command...>: stdout and exit code into files
  local side=$1 rc=0; shift
  timeout 20 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}
compare() {   # compare <what> <lines>
  answer sh bash "$SCRIPTS/iso.sh" --list
  answer rs "$bin" iso --list
  same_answer "$1"
  check_eq "$1: lines and exit code" "$2 0" "$(wc -l < "$WORK/sh.out" | tr -d ' ') $(cat "$WORK/sh.rc")"
}
compare_dir() {
  answer sh bash "$SCRIPTS/iso.sh" --dir
  answer rs "$bin" iso --dir
  same_answer "$1"
}

echo "-- shell and Rust give the same lines"
rm -f "$WORK/incus.json"
compare "an empty library" 0
head -c 100 /dev/zero > "$LIB/b.iso"; head -c 5 /dev/zero > "$LIB/A.ISO"; : > "$LIB/empty.Iso"
compare "images without meta files, no incus answer" 3
printf 'algo=sha256\nhash=abcdef\nverified=yes\nsource=https://example.test/b.iso\nadded=2026-12-01 10:00\n' > "$LIB/b.iso.meta"
printf 'algo=sha512\nhash=a=b=c\nverified=no\nsource=\nsource=second\n' > "$LIB/A.ISO.meta"
compare "meta files, a value with =, a key twice, an empty value" 3
printf 'algo=sha256\nhash=x\nverified=yes\nsource=/tmp/x.iso' > "$LIB/empty.Iso.meta"
compare "a meta file without the last newline" 3
mkdir "$LIB/dir.iso"; : > "$LIB/.hidden.iso"; : > "$LIB/note.txt"; : > "$LIB/x.iso.part"; ln -s b.iso "$LIB/link.iso"; ln -s nowhere "$LIB/broken.iso"
compare "a folder, a hidden file, other files, a link and a broken link" 4

cat > "$WORK/incus.json" <<JSON
[{"name":"vm1","devices":{"iso":{"type":"disk","source":"$LIB/b.iso"},"root":{"type":"disk","path":"/"}}},
 {"name":"vm2","devices":{"cd":{"type":"disk","source":"$LIB/b.iso"},"nic":{"type":"nic","source":"$LIB/b.iso"}}},
 {"name":"ct"},
 {"name":"vm3","devices":{"x":{"type":"disk","source":"$LIB/A.ISO"}}}]
JSON
compare "instances that use images" 4
echo 'not json' > "$WORK/incus.json"
compare "an answer that is not JSON" 4
echo '{"name":"x"}' > "$WORK/incus.json"
compare "an answer that is no list" 4
rm -f "$WORK/incus.json"
printf 'verified=\nalgo=\n' > "$LIB/b.iso.meta"
compare "empty values are dashes, an empty verified is no" 4

echo "-- the folder"
compare_dir "HS_ISO_DIR"
unset HS_ISO_DIR
compare_dir "the default"
echo "/srv/images" > "$SETTINGS/isoDir"
compare_dir "the setting isoDir"
printf 'first\nsecond\n' > "$SETTINGS/isoDir"
compare_dir "a setting of two lines"
: > "$SETTINGS/isoDir"
compare_dir "an empty setting"
export HS_ISO_DIR=
compare_dir "an empty HS_ISO_DIR"
export HS_ISO_DIR=$LIB

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys iso list
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys iso dir
check_eq "the rows run hobnix iso --list and --dir" "iso --list
iso --dir" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/iso.sh" --list
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys iso list
  same_answer "hs sys iso list without the program runs iso.sh"
fi
finish

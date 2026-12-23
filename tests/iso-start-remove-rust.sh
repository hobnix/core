#!/usr/bin/env bash
# hs sys iso start remove: the Rust change (rust:iso, hobnix_core::ops "iso remove", inline) and scripts/iso-change.sh start side by side. Each side
# starts from its own copy of the same library (the same files, links and folders) and must leave the same stdout, the same exit code and the
# same files, links and folders (kind, size, link target), byte for byte. A link in the library is removed and never followed: the file it points
# to, outside the library, stays. A name that is not one plain file name changes nothing.
# One difference is deliberate: a record (`<name>.meta`) that cannot be deleted. The script ends with the exit code of `rm` and prints no
# status; the program answers `status refused`, code `iso.delete-failed` (a new code, scripts/lib/error-codes.tsv), exit 1. Both leave the same
# files (the image is gone, the record stays), and that is what is compared there.
# `start add` is not changed: it stays on the script (a background job), the row runs the script for it.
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
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_SCRIPTS=$SCRIPTS
export HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings
mkdir -p "$HS_STATE_DIR" "$HS_SETTINGS_DIR"

for side in sh rs; do   # the program passes a script only the variables on its list, so each side has its own pretended Incus
  cat > "$WORK/incus-$side" <<SH
#!/usr/bin/env bash
[ "\$1" = query ] || exit 2
cat "$WORK/$side/incus.json" 2>/dev/null || exit 1
SH
  chmod +x "$WORK/incus-$side"
done

build() {   # build <side>: the library of one side, and what lies outside it
  local side=$1 dir=$WORK/$1/iso out=$WORK/$1/outside
  rm -rf "${WORK:?}/$side"; mkdir -p "$dir/sub" "$dir/folder.iso" "$out"
  : > "$dir/free.iso"; : > "$dir/free.iso.meta"; printf 'data' > "$dir/nometa.iso"; : > "$dir/used.iso"; : > "$dir/Upper.ISO"
  : > "$dir/onlymeta.iso.meta"; : > "$dir/sub/x.iso"; : > "$dir/sub/x.iso.meta"
  printf 'precious' > "$out/target.bin"; printf 'precious' > "$out/record.bin"
  ln -s "$out/target.bin" "$dir/link.iso"; ln -s "$out/record.bin" "$dir/linkrec.iso.meta"; : > "$dir/linkrec.iso"
  ln -s "$out/gone.bin" "$dir/dangling.iso"
  ln -s "$dir/free.iso" "$dir/inside.iso"
  [ -n "${NO_INCUS:-}" ] || printf '[{"name":"vm1","devices":{"d":{"type":"disk","source":"%s/used.iso"}}}]\n' "$dir" > "$WORK/$side/incus.json"
}
tree() {    # tree <side>: what is in the library and outside it (paths relative to the side)
  ( cd "$WORK/$1" && find iso outside -printf '%p %y %s %l\n' | sed "s|$WORK/$1|W|g" | sort )
}
run() {     # run <what> <words after start...>: the same answer, the same exit code and the same files
  local what=$1; shift
  build sh; build rs
  local rcs=0 rcr=0
  HS_INCUS=$WORK/incus-sh HS_ISO_DIR=$WORK/sh/iso timeout 30 bash "$SCRIPTS/iso-change.sh" start "$@" </dev/null >"$WORK/sh.out" 2>"$WORK/sh.err" || rcs=$?
  HS_INCUS=$WORK/incus-rs HS_ISO_DIR=$WORK/rs/iso timeout 30 "$bin" iso start "$@" </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err" || rcr=$?
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && [ "$rcs" = "$rcr" ]; then pass "same answer: $what"
  else fail "differs: $what: sh rc $rcs $(cat -A "$WORK/sh.out" | head -c 500) | rs rc $rcr $(cat -A "$WORK/rs.out" | head -c 500) $(head -c 300 "$WORK/rs.err")"; fi
  if [ "$(tree sh)" = "$(tree rs)" ]; then pass "same files: $what"; else fail "files differ: $what: $(diff <(tree sh) <(tree rs) | head -c 600)"; fi
  RS_RC=$rcr
}
gone() { [ ! -e "$WORK/rs/iso/$1" ] && [ ! -L "$WORK/rs/iso/$1" ]; }

echo "-- removing"
run "an image and its record" remove free.iso --confirm free.iso
[ "$RS_RC" = 0 ] && grep -qx "status	done" "$WORK/rs.out" && gone free.iso && gone free.iso.meta && pass "free.iso and its record are gone" || fail "free.iso and its record are gone"
run "an image without a record" remove nometa.iso --confirm nometa.iso
gone nometa.iso && pass "nometa.iso is gone" || fail "nometa.iso is gone"
run "an upper case ending" remove Upper.ISO --confirm Upper.ISO
run "the last --confirm counts" remove free.iso --confirm other.iso --confirm free.iso
gone free.iso && pass "the last confirmation counted" || fail "the last confirmation counted"
run "options of add are ignored by a removal" remove free.iso --confirm free.iso --name x.iso --checksum zz --no-checksum
run "a link to a file outside: the link goes, the file stays" remove link.iso --confirm link.iso
gone link.iso && [ -f "$WORK/rs/outside/target.bin" ] && pass "the link is gone, its target stays" || fail "the link is gone, its target stays"
run "a link to an image inside the library" remove inside.iso --confirm inside.iso
[ -e "$WORK/rs/iso/free.iso" ] && pass "the image behind the link stays" || fail "the image behind the link stays"
run "a record that is a link: the link goes, its target stays" remove linkrec.iso --confirm linkrec.iso
gone linkrec.iso.meta && [ -f "$WORK/rs/outside/record.bin" ] && pass "the record link is gone, its target stays" || fail "the record link is gone, its target stays"

echo "-- refused, and nothing changes"
run "no confirmation" remove free.iso
check_eq "the answer asks for the name" "status	refused|reason	type the name to confirm: free.iso|code	confirm.missing|" "$(tr '\n' '|' < "$WORK/rs.out")"
run "an empty confirmation" remove free.iso --confirm ""
run "another name" remove free.iso --confirm used.iso
run "another case" remove free.iso --confirm FREE.iso
run "a confirmation with a space" remove free.iso --confirm "free.iso "
run "attached to an instance" remove used.iso --confirm used.iso
check_eq "attached" "status	refused|reason	'used.iso' is attached to vm1. Detach it there first.|code	iso.attached|" "$(tr '\n' '|' < "$WORK/rs.out")"
run "no such image" remove none.iso --confirm none.iso
run "only a record is there" remove onlymeta.iso --confirm onlymeta.iso
run "a link that leads nowhere" remove dangling.iso --confirm dangling.iso
run "a folder" remove folder.iso --confirm folder.iso
for bad in "../outside/target.bin" "../outside/record.bin" "sub/x.iso" "./free.iso" "/etc/passwd" "." ".." "" "free" "free.iso/" "free.is" ".iso" "a b.iso" "free.iso.meta"; do
  run "invalid name '$bad'" remove "$bad" --confirm "$bad"
done
[ -f "$WORK/rs/outside/target.bin" ] && [ -f "$WORK/rs/outside/record.bin" ] && [ -f "$WORK/rs/iso/sub/x.iso" ] && pass "nothing outside the library was touched" || fail "nothing outside the library was touched"
run "a name with 82 characters" remove "$(printf 'a%.0s' $(seq 82)).iso" --confirm "$(printf 'a%.0s' $(seq 82)).iso"

echo "-- no answer from Incus"
NO_INCUS=1 run "Incus does not answer" remove used.iso --confirm used.iso
NO_INCUS=1 run "Incus does not answer, an image nobody uses" remove free.iso --confirm free.iso

echo "-- every other shape is the script's"
run "no words" ""
run "an unknown action" frobnicate x
run "no name" remove
run "--confirm without a value" remove free.iso --confirm
run "an unknown option" remove free.iso --confirm free.iso --evil
run "a stray word" remove free.iso --confirm free.iso extra
run "an option without a value (--name)" remove free.iso --confirm free.iso --name

echo "-- a record that cannot be deleted"
build sh; build rs
rm -f "$WORK/sh/iso/free.iso.meta" "$WORK/rs/iso/free.iso.meta"
mkdir -p "$WORK/sh/iso/free.iso.meta/inner" "$WORK/rs/iso/free.iso.meta/inner"
HS_INCUS=$WORK/incus-sh HS_ISO_DIR=$WORK/sh/iso timeout 30 bash "$SCRIPTS/iso-change.sh" start remove free.iso --confirm free.iso </dev/null >"$WORK/sh.out" 2>/dev/null; rcs=$?
HS_INCUS=$WORK/incus-rs HS_ISO_DIR=$WORK/rs/iso timeout 30 "$bin" iso start remove free.iso --confirm free.iso </dev/null >"$WORK/rs.out" 2>/dev/null; rcr=$?
[ "$rcs" != 0 ] && pass "the script fails" || fail "the script fails"
check_eq "the program refuses with a code" "1 status	refused|reason	free.iso could not be deleted.|code	iso.delete-failed|" "$rcr $(tr '\n' '|' < "$WORK/rs.out")"
[ "$(tree sh)" = "$(tree rs)" ] && pass "same files after a failed deletion" || fail "same files after a failed deletion: $(diff <(tree sh) <(tree rs) | head -c 400)"
gone free.iso && [ -d "$WORK/rs/iso/free.iso.meta/inner" ] && pass "the image is gone, the record stays" || fail "the image is gone, the record stays"

echo "-- start add and the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys iso start remove free.iso --confirm free.iso >/dev/null 2>&1 || true
check_eq "the row runs hobnix iso start remove ..." "iso start remove free.iso --confirm free.iso" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
build sh; build rs
HS_ISO_DIR=$WORK/sh/iso bash "$SCRIPTS/iso-change.sh" start add "$WORK/sh/outside/target.bin" --name x.iso --no-checksum </dev/null >"$WORK/sh.out" 2>"$WORK/sh.err"; rcs=$?
HS_ISO_DIR=$WORK/rs/iso "$bin" iso start add "$WORK/rs/outside/target.bin" --name x.iso --no-checksum </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err"; rcr=$?
sed -i "s|$WORK/sh|W|g" "$WORK/sh.out" "$WORK/sh.err"; sed -i "s|$WORK/rs|W|g" "$WORK/rs.out" "$WORK/rs.err"
[ "$rcs" = "$rcr" ] && pass "start add: the same exit code ($rcs) through the program as from the script" || fail "start add: exit codes $rcs and $rcr: $(head -c 300 "$WORK/rs.err")"
[ "$(sed 's/^unit.*//' "$WORK/sh.out")" = "$(sed 's/^unit.*//' "$WORK/rs.out")" ] && pass "start add: the same answer" || fail "start add: $(cat "$WORK/sh.out") | $(cat "$WORK/rs.out")"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  build sh; build rs
  HS_ISO_DIR=$WORK/sh/iso bash "$SCRIPTS/iso-change.sh" start remove free.iso --confirm free.iso >"$WORK/sh.out" 2>&1; rcs=$?
  HS_ISO_DIR=$WORK/rs/iso HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys iso start remove free.iso --confirm free.iso >"$WORK/rs.out" 2>&1; rcr=$?
  [ "$rcs" = "$rcr" ] && cmp -s "$WORK/sh.out" "$WORK/rs.out" && [ "$(tree sh)" = "$(tree rs)" ] && pass "without the program, hs sys iso start remove runs the script" || fail "fallback differs: $rcs $rcr $(cat "$WORK/rs.out" | head -c 300)"
fi
finish

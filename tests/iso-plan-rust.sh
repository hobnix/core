#!/usr/bin/env bash
# hs sys iso plan add|remove: the Rust operation (rust:iso, hobnix_core::ops "iso plan") and scripts/iso-change.sh plan side by side, over the
# same library folder, the same pretended Incus (HS_INCUS), the same pretended curl (HS_CURL) and df (first in PATH). The contract of the row is
# stdout and the exit code (0 allowed, 1 refused, 2 the checksum is missing): both must be the same, byte for byte. Sizes are those of sparse
# files, so that the sizes of numfmt (`4.4G`, `1.0M`, `10K`) are compared for many values. The arguments of curl are written down on both sides
# and compared (no new network behaviour). Not compared, because the script differs or the row does not promise it:
#   - a machine without jq (the script then says no instance uses an image; the program does not need jq);
#   - a file that cannot be read (-r is true for root);
#   - the folder that the script makes when it is missing (a plan of the program creates nothing; the answers are compared).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v jq >/dev/null 2>&1 || { echo "  skip  needs jq (the script uses it)"; exit 77; }
command -v numfmt >/dev/null 2>&1 || { echo "  skip  needs numfmt (the script uses it)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C HS_SCRIPTS=$SCRIPTS
LIB=$WORK/iso; mkdir -p "$LIB"
SRC=$WORK/src; mkdir -p "$SRC"
export HS_STATE_DIR=$WORK/state HS_SETTINGS_DIR=$WORK/settings HS_ISO_DIR=$LIB
mkdir -p "$HS_STATE_DIR" "$HS_SETTINGS_DIR" "$WORK/bin"

INCUS=$WORK/incus; cat > "$INCUS" <<SH
#!/usr/bin/env bash
[ "\$1" = query ] || exit 2
cat "$WORK/incus.json" 2>/dev/null || exit 1
SH
chmod +x "$INCUS"; export HS_INCUS=$INCUS
CURL=$WORK/curl; cat > "$CURL" <<SH
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "$WORK/curl-args"
cat "$WORK/curl-answer" 2>/dev/null
SH
chmod +x "$CURL"; export HS_CURL=$CURL
cat > "$WORK/bin/df" <<SH
#!/usr/bin/env bash
[ -s "$WORK/df-free" ] || exit 1
printf 'Filesystem 1-blocks Used Available Capacity Mounted on\nfake 1000 1 %s 1%% /\n' "\$(cat "$WORK/df-free")"
SH
chmod +x "$WORK/bin/df"; export PATH="$WORK/bin:$PATH"
echo 100000000000000 > "$WORK/df-free"

answer() {   # answer <side> <command...>
  local side=$1 rc=0; shift
  timeout 30 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
same_answer() {
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 700) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 700) $(head -c 300 "$WORK/rs.err")"; fi
}
plan() {   # plan <what> <words after plan...>: the same stdout and exit code from the script and from the program
  local what=$1; shift
  rm -f "$WORK/curl-args"; answer sh bash "$SCRIPTS/iso-change.sh" plan "$@"; mv -f "$WORK/curl-args" "$WORK/sh.curl" 2>/dev/null || : > "$WORK/sh.curl"
  mkdir -p "${LIB:?}"
  rm -f "$WORK/curl-args"; answer rs "$bin" iso plan "$@"; mv -f "$WORK/curl-args" "$WORK/rs.curl" 2>/dev/null || : > "$WORK/rs.curl"
  same_answer "$what"
  cmp -s "$WORK/sh.curl" "$WORK/rs.curl" && pass "same curl calls: $what" || fail "curl calls differ: $what: $(cat "$WORK/sh.curl") | $(cat "$WORK/rs.curl")"
}
first() { head -n "${2:-3}" "$WORK/rs.out" | tr '\n' '|'; }
clear_library() { rm -rf "${LIB:?}"; mkdir -p "${LIB:?}"; }
SUM256=$(printf 'a%.0s' $(seq 64)); SUM512=$(printf 'b%.0s' $(seq 128))
mkfile() { : > "$1"; [ -z "${2:-}" ] || truncate -s "$2" "$1"; }

echo "-- remove"
clear_library; mkfile "$LIB/free.iso"; mkfile "$LIB/used.iso"; mkfile "$LIB/Upper.ISO"; mkfile "$LIB/free.iso.meta"
printf '[{"name":"vm1","devices":{"d":{"type":"disk","source":"%s/used.iso"}}},{"name":"vm2","devices":{"d":{"type":"disk","source":"%s/used.iso"},"e":{"type":"disk","source":"/x"}}}]\n' "$LIB" "$LIB" > "$WORK/incus.json"
plan "remove an image nobody uses" remove free.iso
check_eq "remove: the plan" "status	ok|heading	remove free.iso from the ISO library|step	delete the image file and its checksum record|" "$(first x 3)"
grep -q "^confirm_name	free.iso$" "$WORK/rs.out" && pass "remove: the name to type" || fail "remove: the name to type"
plan "remove, upper case ending" remove Upper.ISO
plan "remove, --confirm is ignored" remove free.iso --confirm free.iso
plan "remove, options of add are ignored" remove free.iso --name x.iso --checksum zz --no-checksum
plan "remove, attached to two instances" remove used.iso
check_eq "remove: attached" "status	refused|reason	'used.iso' is attached to vm1,vm2. Detach it there first.|code	iso.attached|" "$(first x 3)"
plan "remove, no such image" remove other.iso
for bad in bad a/b.iso ../x.iso .iso x.is .iso.iso "a b.iso" "$(printf 'a%.0s' $(seq 82)).iso" ""; do plan "remove, invalid name '$bad'" remove "$bad"; done
plan "remove, the longest name" remove "$(printf 'a%.0s' $(seq 81)).iso"
mkfile "$LIB/$(printf 'a%.0s' $(seq 81)).iso"
plan "remove, the longest name exists" remove "$(printf 'a%.0s' $(seq 81)).iso"
mkfile "$SRC/real.bin"; ln -s "$SRC/real.bin" "$LIB/link.iso"; ln -s "$SRC/gone.bin" "$LIB/dangling.iso"; mkdir "$LIB/folder.iso"
plan "remove, a link to a file" remove link.iso
plan "remove, a link that leads nowhere" remove dangling.iso
plan "remove, a folder" remove folder.iso
rm -f "$WORK/incus.json"
plan "remove, Incus gives no answer" remove used.iso
clear_library
plan "remove, an empty library" remove free.iso

echo "-- add from a file"
clear_library; rm -f "$WORK/incus.json"
mkfile "$SRC/debian.iso" 4700000000; mkfile "$SRC/small.iso"; mkfile "$SRC/two words.iso" 10; mkfile "$SRC/up.ISO" 1025
plan "add, a SHA-256" add "$SRC/debian.iso" --checksum "$SUM256"
check_eq "add: the plan" "status	ok|heading	add debian.iso to the ISO library|step	copy $SRC/debian.iso (4.4G) into $LIB|" "$(first x 3)"
plan "add, a SHA-512" add "$SRC/debian.iso" --checksum "$SUM512"
plan "add, a prefix that fits" add "$SRC/debian.iso" --checksum "sha256:$SUM256"
plan "add, a SHA-512 prefix that fits" add "$SRC/debian.iso" --checksum "sha512:$SUM512"
plan "add, upper case hex and prefix" add "$SRC/debian.iso" --checksum "SHA256:$(echo "$SUM256" | tr a-f A-F)"
plan "add, a prefix that does not fit" add "$SRC/debian.iso" --checksum "sha512:$SUM256"
plan "add, a prefix that does not fit (the other way)" add "$SRC/debian.iso" --checksum "sha256:$SUM512"
plan "add, no checksum" add "$SRC/debian.iso" --no-checksum
plan "add, an empty file, no checksum" add "$SRC/small.iso" --no-checksum
plan "add, the checksum is missing" add "$SRC/debian.iso"
check_eq "add: needs" "status	needs|needs	checksum| rc 2" "$(first x 2) rc $(cat "$WORK/rs.rc")"
plan "add, an empty checksum is no checksum" add "$SRC/debian.iso" --checksum ""
plan "add, an empty checksum and --no-checksum" add "$SRC/debian.iso" --checksum "" --no-checksum
plan "add, both checksum and --no-checksum" add "$SRC/debian.iso" --checksum "$SUM256" --no-checksum
plan "add, not hexadecimal" add "$SRC/debian.iso" --checksum "$(printf 'g%.0s' $(seq 64))"
plan "add, only a prefix" add "$SRC/debian.iso" --checksum "sha256:"
plan "add, 63 characters" add "$SRC/debian.iso" --checksum "${SUM256%?}"
plan "add, 65 characters" add "$SRC/debian.iso" --checksum "${SUM256}a"
plan "add, 100 characters" add "$SRC/debian.iso" --checksum "$(printf 'a%.0s' $(seq 100))"
plan "add, a name with --name" add "$SRC/debian.iso" --name other.iso --checksum "$SUM256"
plan "add, an empty --name is no name" add "$SRC/debian.iso" --name "" --checksum "$SUM256"
plan "add, a --name that is not valid" add "$SRC/debian.iso" --name other --checksum "$SUM256"
plan "add, a --name with a slash" add "$SRC/debian.iso" --name sub/other.iso --checksum "$SUM256"
plan "add, a --name of 82 characters" add "$SRC/debian.iso" --name "$(printf 'a%.0s' $(seq 78)).iso" --checksum "$SUM256"
plan "add, a --name of 85 characters" add "$SRC/debian.iso" --name "$(printf 'a%.0s' $(seq 82)).iso" --checksum "$SUM256"
plan "add, a name that is no .iso" add "$SRC/real.bin" --checksum "$SUM256"
plan "add, a path with a space" add "$SRC/two words.iso" --checksum "$SUM256"
plan "add, an upper case ending" add "$SRC/up.ISO" --checksum "$SUM256"
plan "add, --confirm belongs to remove" add "$SRC/debian.iso" --checksum "$SUM256" --confirm x
plan "add, an empty --confirm is nothing" add "$SRC/debian.iso" --checksum "$SUM256" --confirm ""
mkfile "$LIB/debian.iso"
plan "add, an image of that name is there" add "$SRC/debian.iso" --checksum "$SUM256"
rm -f "$LIB/debian.iso"; ln -s "$SRC/gone" "$LIB/debian.iso"
plan "add, a link that leads nowhere is not an image" add "$SRC/debian.iso" --checksum "$SUM256"
rm -f "$LIB/debian.iso"; mkdir "$LIB/debian.iso"
plan "add, a folder of that name" add "$SRC/debian.iso" --checksum "$SUM256"
rmdir "$LIB/debian.iso"
mkfile "$LIB/inside.iso"
plan "add, a file in the library" add "$LIB/inside.iso" --checksum "$SUM256"
plan "add, a file in the library by another name" add "$LIB/inside.iso" --name x.iso --checksum "$SUM256"
plan "add, a relative path" add "debian.iso" --checksum "$SUM256"
plan "add, a path that is not there" add "$SRC/none.iso" --checksum "$SUM256"
plan "add, a folder" add "$SRC" --name x.iso --checksum "$SUM256"
plan "add, .. in a path" add "$SRC/../src/debian.iso" --checksum "$SUM256"
plan "add, a letter that is not allowed" add "$SRC/de'bian.iso" --checksum "$SUM256"
plan "add, a dollar sign" add '/tmp/$x.iso' --checksum "$SUM256"
mkfile "$SRC/back\\slash.iso" 5; plan "add, a backslash is no letter of the class" add "$SRC/back\\slash.iso" --checksum "$SUM256"
ln -s "$SRC/debian.iso" "$SRC/link.iso"
plan "add, a link: its size is the size of the link" add "$SRC/link.iso" --checksum "$SUM256"
plan "add, ftp" add "ftp://example.org/a.iso" --checksum "$SUM256"
plan "add, an empty source" add "" --checksum "$SUM256"
plan "add, a source with a letter in front" add "x/y.iso" --checksum "$SUM256"

echo "-- sizes as numfmt shows them, and the room"
for n in 1 1023 1024 1025 2047 2048 10239 10240 10241 1048575 1048576 1048577 10485759 10485760 10485761 1073741823 1073741824 4700000000 1023999 1024000 1048000 999999999999 1099511627776; do
  mkfile "$SRC/size.iso" "$n"
  echo 100000000000000000 > "$WORK/df-free"
  plan "size $n fits" add "$SRC/size.iso" --checksum "$SUM256"
  echo 1 > "$WORK/df-free"
  plan "size $n does not fit in 1 byte" add "$SRC/size.iso" --checksum "$SUM256"
done
for free in 1023 1024 5000 1048577 4699999999 4700000000 4700000001; do
  mkfile "$SRC/size.iso" 4700000000; echo "$free" > "$WORK/df-free"
  plan "4700000000 bytes, $free free" add "$SRC/size.iso" --checksum "$SUM256"
done
mkfile "$SRC/size.iso" 100; echo 1 > "$WORK/df-free"
plan "a size of zero is not checked" add "$SRC/small.iso" --checksum "$SUM256"
rm -f "$WORK/df-free"
plan "df gives nothing: no check" add "$SRC/size.iso" --checksum "$SUM256"
echo 1 > "$WORK/df-free"; rm -rf "${LIB:?}"
plan "the folder is not there yet, 100 bytes do not fit in 1" add "$SRC/size.iso" --checksum "$SUM256"
echo 100000000000000 > "$WORK/df-free"; rm -rf "${LIB:?}"
plan "the folder is not there yet" add "$SRC/size.iso" --checksum "$SUM256"
mkdir -p "${LIB:?}"

echo "-- add from a URL"
printf 'HTTP/1.1 200 OK\r\nContent-Length: 4700000000\r\n\r\n' > "$WORK/curl-answer"
plan "add, https" add "https://example.org/debian.iso" --checksum "$SUM256"
check_eq "url: the plan" "status	ok|heading	add debian.iso to the ISO library|step	download https://example.org/debian.iso (4.4G) into $LIB|" "$(first x 3)"
check_eq "url: curl got the flags of the script" "-sIL --max-time 8 --proto =http,https -- https://example.org/debian.iso" "$(cat "$WORK/rs.curl")"
plan "add, http warns" add "http://example.org/debian.iso" --no-checksum
plan "add, a query and a fragment-less name" add "https://example.org/dl/debian.iso?mirror=1&x=y" --checksum "$SUM256"
plan "add, a fragment is not allowed" add "https://example.org/debian.iso#frag" --checksum "$SUM256"
plan "add, a port" add "https://example.org:8443/debian.iso" --checksum "$SUM256"
plan "add, a port of six digits" add "https://example.org:123456/debian.iso" --checksum "$SUM256"
plan "add, a port of five digits and no path" add "https://example.org:12345" --name x.iso --checksum "$SUM256"
plan "add, a port without digits" add "https://example.org:/a.iso" --checksum "$SUM256"
plan "add, no path" add "https://example.org" --name x.iso --checksum "$SUM256"
plan "add, a slash only" add "https://example.org/" --name x.iso --checksum "$SUM256"
plan "add, no name in the URL" add "https://example.org/dl/" --checksum "$SUM256"
plan "add, user and password" add "https://user:pass@example.org/a.iso" --checksum "$SUM256"
plan "add, a space" add "https://example.org/a b.iso" --checksum "$SUM256"
plan "add, a semicolon and an ampersand are letters of the class" add 'https://example.org/a;c&d=e.iso' --checksum "$SUM256"
plan "add, a backslash in a URL" add 'https://example.org/a\b.iso' --checksum "$SUM256"
plan "add, upper case scheme" add "HTTP://example.org/a.iso" --checksum "$SUM256"
plan "add, no host" add "https:///a.iso" --checksum "$SUM256"
plan "add, a URL of 1000 characters" add "https://example.org/$(printf 'a%.0s' $(seq 971)).iso" --checksum "$SUM256"
plan "add, a URL of 1001 characters" add "https://example.org/$(printf 'a%.0s' $(seq 972)).iso" --checksum "$SUM256"
for host in localhost LOCALHOST localhost. foo.localhost foo.localhost. .localhost 127.0.0.1 127.1 0.0.0.0 0.1.2.3 169.254.169.254 169.254.1 10.0.0.1 192.168.1.1 1.2.3.4 255.255.255.255 999.1.1.1 1.2.3 1.2.3.4.5 01.2.3.4 2130706433 0x7f.1 0X7f.0.0.1 1.0x2.3.4 0177.0.0.1 1.2.3.4. example.org. ex-ample_x.org a..b; do
  plan "add, host $host" add "https://$host/a.iso" --checksum "$SUM256"
done
plan "add, host with a port, local" add "https://localhost:8080/a.iso" --checksum "$SUM256"
printf 'HTTP/1.1 200 OK\r\nServer: x\r\n\r\n' > "$WORK/curl-answer"
plan "add, no Content-Length" add "https://example.org/debian.iso" --checksum "$SUM256"
printf 'HTTP/1.1 302 Found\r\ncontent-length: 5\r\nLocation: y\r\n\r\nHTTP/2 200\r\nCONTENT-LENGTH: 2048\r\n\r\n' > "$WORK/curl-answer"
plan "add, a redirect: the last length counts" add "https://example.org/debian.iso" --checksum "$SUM256"
printf 'Content-Length: 12abc\n' > "$WORK/curl-answer"
plan "add, a length with letters after the digits" add "https://example.org/debian.iso" --checksum "$SUM256"
printf 'Content-Length: 1000\n' > "$WORK/curl-answer"; echo 10 > "$WORK/df-free"
plan "add, a URL that does not fit" add "https://example.org/debian.iso" --checksum "$SUM256"
echo 100000000000000 > "$WORK/df-free"
rm -f "$WORK/curl-answer"
plan "add, curl answers nothing" add "https://example.org/debian.iso" --checksum "$SUM256"
plan "add, a URL needs a checksum" add "https://example.org/debian.iso"
check_eq "url without a checksum asks no server" "" "$(cat "$WORK/rs.curl")"

echo "-- every other shape is the script's"
plan "no words"
plan "an unknown action" frobnicate x
plan "no source" add
plan "no name for remove" remove
plan "--name without a value" add "$SRC/debian.iso" --name
plan "--checksum without a value" add "$SRC/debian.iso" --checksum
plan "--confirm without a value" remove free.iso --confirm
plan "an unknown option" add "$SRC/debian.iso" --evil
plan "a stray word" add "$SRC/debian.iso" extra
plan "an option as the value of --name" add "$SRC/debian.iso" --name --checksum "$SUM256"

echo "-- nothing is written"
before=$(find "$LIB" "$SRC" "$HS_STATE_DIR" -printf '%p %y %s\n' | sort)
"$bin" iso plan add "$SRC/debian.iso" --checksum "$SUM256" >/dev/null 2>&1 || true
"$bin" iso plan remove free.iso >/dev/null 2>&1 || true
check_eq "no file was made or changed" "$before" "$(find "$LIB" "$SRC" "$HS_STATE_DIR" -printf '%p %y %s\n' | sort)"

echo "-- the rows"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys iso plan add "$SRC/debian.iso" --no-checksum
check_eq "the plan row runs hobnix iso plan add ..." "iso plan add $SRC/debian.iso --no-checksum" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
rm -f "$WORK/hobnix-words"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys iso start remove free.iso --confirm free.iso
check_eq "the start row runs hobnix iso start remove ... (tests/iso-start-remove-rust.sh does the rest)" "iso start remove free.iso --confirm free.iso" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/iso-change.sh" plan add "$SRC/debian.iso" --no-checksum
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys iso plan add "$SRC/debian.iso" --no-checksum
  same_answer "hs sys iso plan without the program runs iso-change.sh"
fi
finish

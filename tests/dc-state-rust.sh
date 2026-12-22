#!/usr/bin/env bash
# hs sys dc state: the Rust operation (rust:dc, hobnix_core::ops "dc state") and dc-cert.sh state side by side, with real openssl (a CA, a
# certificate it signed, a certificate that is self-signed) and a fake incus that runs the commands of the "controller" here, in a folder of
# its own (as tests/dc-cert.sh does). The contract of the row is stdout and the exit code: both must be the same, byte for byte, including
# the days left (both are run in the same second, and the days are whole).
# Not compared, because the row does not promise it: the text of the refusal for a server without a domain (the shell writes it on stdout
# with a mark, the program on stderr): only the exit code is compared; the order of the `subject=` text of openssl is whatever openssl writes,
# the same on both sides.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one, off Linux or without openssl, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v openssl >/dev/null 2>&1 || { echo "  skip  needs openssl"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC
export HS_STATE_DIR=$WORK/state HS_DC_REALM=ad.home.lan HS_DC=dc2 HS_DC_TLS=$WORK/dc2/tls HS_INCUS=$WORK/incus HS_MACHINE_FILE=$WORK/machine.toml
mkdir -p "$HS_STATE_DIR" "$HS_DC_TLS"
: > "$HS_MACHINE_FILE"

# a fake incus: info and list answer for the instance dc2 unless the test says there is none; exec runs the command here
cat > "$HS_INCUS" <<FAKE
#!/usr/bin/env bash
case "\$1" in
  info) [ ! -e "$WORK/no-dc" ] && [ "\$2" = dc2 ] || exit 1; exit 0 ;;
  list) if [ -e "$WORK/no-dc" ]; then echo '[]'; else echo '[{"name":"dc2","type":"container","status":"Running","expanded_devices":{}}]'; fi; exit 0 ;;
  exec) shift 2; [ "\$1" != -- ] || shift; exec "\$@" ;;
esac
FAKE
chmod +x "$HS_INCUS"

# the files: a CA, a certificate it signed (for the controller and the domain) and a self-signed certificate
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$WORK/ca.key" -out "$WORK/ca.pem" -days 3650 -subj "/O=ad.home.lan/CN=ad.home.lan CA" >/dev/null 2>&1
openssl req -new -newkey rsa:2048 -nodes -keyout "$WORK/dc.key" -out "$WORK/dc.csr" -subj "/CN=dc2.ad.home.lan" >/dev/null 2>&1
printf 'subjectAltName=DNS:dc2.ad.home.lan,DNS:ad.home.lan\n' > "$WORK/ext"
openssl x509 -req -in "$WORK/dc.csr" -CA "$WORK/ca.pem" -CAkey "$WORK/ca.key" -CAcreateserial -days 825 -extfile "$WORK/ext" -out "$WORK/dc.pem" >/dev/null 2>&1
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$WORK/self.key" -out "$WORK/self.pem" -days 30 -subj "/CN=dc2" -addext "subjectAltName=DNS:dc2" >/dev/null 2>&1

answer() {   # answer <side> <command...>
  local side=$1 rc=0; shift
  timeout 60 "$@" </dev/null >"$WORK/$side.out" 2>"$WORK/$side.err" || rc=$?
  echo "$rc" > "$WORK/$side.rc"
}
compare() {   # compare <what> [rc-only]
  answer sh bash "$SCRIPTS/dc-cert.sh" state
  answer rs "$bin" dc state
  if [ "${2:-}" = rc-only ]; then
    if [ "$(cat "$WORK/sh.rc")" = "$(cat "$WORK/rs.rc")" ] && [ "$(cat "$WORK/rs.rc")" != 0 ]; then pass "same exit code, a refusal: $1"
    else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") | rs rc $(cat "$WORK/rs.rc")"; fi
  elif cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $1"
  else fail "differs: $1: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | head -c 800) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | head -c 800) $(head -c 300 "$WORK/rs.err")"; fi
}
put() { cp "$WORK/$1" "$HS_DC_TLS/cert.pem"; cp "$WORK/$2" "$HS_DC_TLS/ca.pem"; }

echo "-- a CA and a certificate that it signed"
cp "$WORK/ca.pem" "$HS_STATE_DIR/dc-ca.pem"
put dc.pem ca.pem
compare "a CA, and the certificate it signed, checked"
check_out "the answer has every line" "^checked	yes" cat "$WORK/rs.out"
check_out "and the days left" "^days_left	82[45]$" cat "$WORK/rs.out"

echo "-- other states"
rm -f "$HS_STATE_DIR/dc-ca.pem"
compare "no CA of this setup"
cp "$WORK/ca.pem" "$HS_STATE_DIR/dc-ca.pem"
: > "$HS_STATE_DIR/dc-ca.pem"
compare "an empty CA file is no CA"
printf 'not a certificate\n' > "$HS_STATE_DIR/dc-ca.pem"
compare "a CA file that openssl cannot read: ca yes and an empty end"
cp "$WORK/ca.pem" "$HS_STATE_DIR/dc-ca.pem"
put self.pem self.pem
compare "a self-signed certificate that checks against itself"
put self.pem ca.pem
compare "a certificate that the CA file does not check"
rm -f "$HS_DC_TLS/cert.pem"
compare "no certificate file: unreadable"
touch "$WORK/no-dc"
compare "no controller instance: none"
rm -f "${WORK:?}/no-dc"
export HS_DC=dc-other
compare "another controller name that is not an instance"
export HS_DC=dc2

echo "-- the domain"
put dc.pem ca.pem
unset HS_DC_REALM
printf 'adDomain = { realm = "AD.HOME.LAN", workgroup = "AD" }\n' > "$HS_MACHINE_FILE"
compare "the realm of machine.toml"
: > "$HS_MACHINE_FILE"
compare "a server without a domain" rc-only
printf 'dcName = "dc2"\nadDomain = { realm = "ad.home.lan", workgroup = "AD" }\n' > "$HS_MACHINE_FILE"
unset HS_DC
compare "the controller named by dcName"
export HS_DC_REALM=ad.home.lan HS_DC=dc2

echo "-- the row"
printf '#!/usr/bin/env bash\necho "$*" >> "%s"\n' "$WORK/hobnix-words" > "$WORK/hobnix-words.sh"; chmod +x "$WORK/hobnix-words.sh"
answer rs env HOBNIX_BIN="$WORK/hobnix-words.sh" HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys dc state
check_eq "the row runs hobnix dc state" "dc state" "$(cat "$WORK/hobnix-words" 2>/dev/null)"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  answer sh bash "$SCRIPTS/dc-cert.sh" state
  answer rs env HS_CALLER=test bash "$SCRIPTS/lib/hs.sh" sys dc state
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "hs sys dc state without the program runs dc-cert.sh"
  else fail "the fallback differs: $(cat "$WORK/sh.out") | $(cat "$WORK/rs.out")"; fi
fi
finish

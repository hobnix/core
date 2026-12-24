#!/usr/bin/env bash
# hs sys apps list: the Rust operation (rust:apps --list, hobnix_core::ops "apps list") and apps-list.sh --list side by side, on the same
# recipe folders, package manifests and fake incus. The contract of the row is stdout and the exit code: both must be the same, byte for byte.
# The probe target is the address incus reports for the instance; the fake incus reports 127.0.0.1 and a loopback listener answers, so neither side
# needs a test knob. A failing check on a running instance is stage on with the flag unhealthy. Not compared: HS_APP_HEALTH_HOST (a knob of the script only; the program never reads it), and an empty instance name.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix. Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_DC HS_MACHINE_FILE HS_REGISTRY HS_APP_HEALTH_HOST
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_RECIPES_DIR=$WORK/recipes HS_STATE_DIR=$WORK/state HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts HS_SETTINGS_DIR=$WORK/state/settings
mkdir -p "$HS_SETTINGS_DIR" "$HS_RECIPES_DIR" "$HS_STATE_DIR" "$WORK/bin" "$HS_PACKAGES_ROOT/packages"

cat > "$WORK/fake.py" <<'PY'
import http.server, socket, threading
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200 if self.path == "/ok" else 500); self.end_headers()
    def log_message(self, *a): pass
web = http.server.HTTPServer(("127.0.0.1", 0), H)
tcp = socket.socket(); tcp.bind(("127.0.0.1", 0)); tcp.listen(5)
dead = socket.socket(); dead.bind(("127.0.0.1", 0)); dp = dead.getsockname()[1]; dead.close()
print(web.server_port, tcp.getsockname()[1], dp, flush=True)
threading.Thread(target=lambda: [tcp.accept()[0].close() for _ in iter(int, 1)], daemon=True).start()
web.serve_forever()
PY
python3 "$WORK/fake.py" > "$WORK/ports" &
FAKE=$!
trap 'kill $FAKE 2>/dev/null' EXIT
for _ in 1 2 3 4 5 6 7 8 9 10; do [ -s "$WORK/ports" ] && break; sleep 0.3; done
read -r WEB TCP DEAD < "$WORK/ports"

# instances file: "<name> <Running|Stopped> <address or ->" per line
fake_incus "$WORK/bin/incus" <<FAKE
f="$WORK/instances"
case "\$*" in
  "list -f csv -c n"|"list -c n -f csv") awk '{print \$1}' "\$f" ;;
  "list -f csv -c ns") awk '{print \$1 "," toupper(\$2)}' "\$f" ;;
  "list -f csv -c n4") awk '{ if (\$3 == "-") print \$1 ","; else print \$1 ",\"" \$3 " (eth0)\"" }' "\$f" ;;
  "list -f json") printf '['; sep=; while read -r n s a; do
      net='{}'; [ "\$a" = - ] || net="{\"eth0\":{\"addresses\":[{\"family\":\"inet\",\"address\":\"\$a\"}]}}"
      printf '%s{"name":"%s","type":"container","status":"%s","state":{"network":%s},"expanded_devices":{}}' "\$sep" "\$n" "\$s" "\$net"; sep=,
    done < "\$f"; printf ']\n' ;;
  *) exit 3 ;;
esac
FAKE
export PATH=$WORK/bin:$PATH
export HS_MACHINE_FILE=$WORK/machine.toml
: > "$WORK/machine.toml"

app() {   # app <name> <health table text> [instance state address]: recipe folder, package manifest, instance
  mkdir -p "$HS_RECIPES_DIR/$1" "$HS_PACKAGES_ROOT/packages/$1"
  printf '# recipe: %s: test\nct=${RECIPE_NAME:-%s-ct}\n' "$1" "$1" > "$HS_RECIPES_DIR/$1/run.sh"
  printf 'name = "%s"\nkind = "recipe"\nversion = "1.0.0"\n%s\n' "$1" "$2" > "$HS_PACKAGES_ROOT/packages/$1/package.toml"
  [ -z "${3:-}" ] || printf '%s-ct %s %s\n' "$1" "$3" "$4" >> "$WORK/instances"
}
same() {
  local a b
  a=$(bash "$root/scripts/apps-list.sh" --list 2>/dev/null </dev/null; echo "rc=$?")
  b=$("$bin" apps --list 2>/dev/null </dev/null; echo "rc=$?")
  check_eq "$1" "$a" "$b"
  [ "$a" = "$b" ] || { printf '%s\n--\n%s\n' "$a" "$b" | head -20; }
}

: > "$WORK/instances"
echo "-- the declared checks"
app httpok "[app.health]
check = \"http\"
port = $WEB
path = \"/ok\"" Running 127.0.0.1
app httpbad "[app.health]
check = \"http\"
port = $WEB
path = \"/bad\"" Running 127.0.0.1
app tcpok "[app.health]
check = \"tcp\"
port = $TCP" Running 127.0.0.1
app tcpdown "[app.health]
check = \"tcp\"
port = $DEAD
timeout = 1" Running 127.0.0.1
app ctonly '[app.health]
check = "container"' Running -
app stopped "[app.health]
check = \"tcp\"
port = $TCP" Stopped 127.0.0.1
app noinstance '[app.health]
check = "container"'
app plain ''
app noaddress "[app.health]
check = \"tcp\"
port = $TCP" Running -
app hostkey "[app.health]
check = \"http\"
port = $WEB
path = \"/ok\"
host = \"203.0.113.9\"
url = \"http://203.0.113.9/\"" Running 127.0.0.1
same "every kind of check"
bash "$root/scripts/apps-list.sh" --list 2>/dev/null | cut -f1-4 | grep -c "unhealthy" | grep -qx 0 && { echo "  FAIL  the fixture has no unhealthy app"; exit 1; }

echo "-- incus does not answer"
mv "$WORK/bin/incus" "$WORK/bin/incus.off"
same "no incus: every app is stopped"
mv "$WORK/bin/incus.off" "$WORK/bin/incus"

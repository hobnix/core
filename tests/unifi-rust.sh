#!/usr/bin/env bash
# hs sys unifi networks|clients|used|reserved in the Rust program (ops/net/unifi.rs) against scripts/unifi.sh: the same lines and exit
# codes from a fake router, and the API key in neither one's arguments. No root, no network.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77);
# CI runs it in the job rust.
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v jq >/dev/null 2>&1 || { echo "  skip  needs jq"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_UNIT HS_CURL
export HS_LANG=en HS_PLAIN=1 HS_CALLER=test LC_ALL=C

B=$WORK/fake; mkdir -p "$B/state" "$B/bin"
export HS_STATE_DIR=$B/state PATH="$B/bin:$PATH"
KEY='k3y-"quoted"\and-secret'

# the fake router: notes its arguments, takes the key from where it was given and answers the list the address ends in
cat > "$B/bin/curl" <<'FAKE'
#!/usr/bin/env bash
dir=$(dirname "$0")/..
printf '%s\n' "$*" >> "$dir/argv"
url="" header=""
while [ $# -gt 0 ]; do
  case "$1" in
    -K) IFS= read -r line; line=${line#header = \"}; line=${line%\"}; line=${line//\\\"/\"}; header=${line//\\\\/\\}; shift ;;
    -H) case "$2" in @*) IFS= read -r header < "${2#@}" ;; esac; shift ;;
    -m|-w|-X) shift ;;
    http*) url=$1 ;;
  esac
  shift
done
printf '%s\n' "$header" > "$dir/header"
[ ! -f "$dir/silent" ] || exit 28
code=200
[ ! -f "$dir/code" ] || code=$(cat "$dir/code")
printf '%s\n%s' "$(cat "$dir/${url##*/}.json")" "$code"
FAKE
chmod +x "$B/bin/curl"

cat > "$B/networkconf.json" <<'JSON'
{"data": [
 {"_id": "a", "name": "LAN", "ip_subnet": "10.10.10.1/24", "dhcpd_enabled": true, "dhcpd_start": "10.10.10.6", "dhcpd_stop": "10.10.10.254"},
 {"_id": "b", "name": "VLAN\t95", "ip_subnet": "10.10.95.1/24"},
 {"_id": "c", "name": "WAN"},
 {"_id": "d", "name": "empty", "ip_subnet": ""}
]}
JSON
cat > "$B/user.json" <<'JSON'
{"data": [
 {"mac": "aa:bb:cc:00:00:01", "name": "web", "use_fixedip": true, "fixed_ip": "10.10.95.20"},
 {"mac": "AA:BB:CC:00:00:02", "hostname": "nas", "use_fixedip": true, "fixed_ip": "10.10.95.3"},
 {"mac": "aa:bb:cc:00:00:03", "name": "", "use_fixedip": true, "fixed_ip": "10.10.95.100"},
 {"mac": "aa:bb:cc:00:00:04", "name": "not fixed", "use_fixedip": false, "fixed_ip": "10.10.95.200"}
]}
JSON
cat > "$B/sta.json" <<'JSON'
{"data": [
 {"mac": "aa:bb:cc:00:00:01", "ip": "10.10.95.20", "hostname": "web-host"},
 {"mac": "aa:bb:cc:00:00:03", "ip": "10.10.95.100", "hostname": "printer"},
 {"mac": "aa:bb:cc:00:00:05", "ip": "10.10.95.20"},
 {"mac": "aa:bb:cc:00:00:06", "ip": "10.10.10.9", "name": "phone"},
 {"mac": "aa:bb:cc:00:00:07"}
]}
JSON

answer() {   # answer <bash|rust> <words...>: stdout and the exit code
  local rc=0 tool=$1; shift
  if [ "$tool" = bash ]; then bash "$SCRIPTS/unifi.sh" "$@" > "$WORK/out" 2>/dev/null </dev/null || rc=$?
  else "$bin" unifi "$@" > "$WORK/out" 2>/dev/null </dev/null || rc=$?; fi
  cat "$WORK/out"; echo "rc=$rc"
}
same() {   # same <what> <words...>
  local what=$1; shift
  check_eq "$what" "$(answer bash "$@")" "$(answer rust "$@")"
}
key_kept() {   # key_kept <bash|rust>
  : > "$B/argv"; rm -f "$B/header"
  answer "$1" networks >/dev/null
  check_eq "$1: the router got the key" "X-API-KEY: $KEY" "$(cat "$B/header")"
  check_eq "$1: the key is in no argument" 0 "$(grep -cF 'k3y-' "$B/argv")"
}

echo "-- not set up"
check_eq "the script says so with exit 2" "rc=2" "$(answer bash networks | tail -n 1)"
check_eq "so does the program, with no line" "rc=2" "$(answer rust networks)"

printf 'https://10.10.10.1\n%s\n' "$KEY" > "$B/state/unifi"
echo "-- the key"
key_kept bash
key_kept rust

echo "-- the reads"
same "networks" networks
same "clients" clients
same "used: reserved and online" used 10.10.95.20
same "used: a name from the host name" used 10.10.95.100
same "used: a free address" used 10.10.95.77
same "reserved" reserved aa:bb:cc:00:00:02
same "reserved: MAC in capitals" reserved AA:BB:CC:00:00:01
same "reserved: none" reserved aa:bb:cc:00:00:09
check_eq "four addresses and the one online only" 4 "$("$bin" unifi clients | wc -l | tr -d ' ')"
check_eq "no address: refused" "rc=1" "$(answer rust used nonsense)"

echo "-- the router says no"
printf 401 > "$B/code"; same "wrong key" clients; same "wrong key, used" used 10.10.95.20; rm "$B/code"
: > "$B/silent"; same "no answer" networks; rm "$B/silent"
finish

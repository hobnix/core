#!/usr/bin/env bash
# hs sys services list|show|app|plan|routes|local-routes|tiles|stats and netmap in the Rust program (ops/net) against the scripts: the same lines and exit codes from a folder of
# service files, a fake /sys/class/net, ip and incus. No root, no network.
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
unset HOBNIX_BIN HOBNIX_LOG HS_UNIT
export HS_LANG=en HS_PLAIN=1 HS_CALLER=test LC_ALL=C

sd=$WORK/services.d; net=$WORK/net
export HS_SERVICES_DIR=$sd HS_STATE_DIR=$WORK/state HS_NET_DIR=$net HS_IP=$WORK/ip HS_INCUS=$WORK/incus HS_HOSTNAME=srv

answer() {   # answer <bash|rust> <script> <script words> <program words>
  local rc=0 words
  if [ "$1" = bash ]; then read -ra words <<<"$3"; bash "$SCRIPTS/$2" "${words[@]}" > "$WORK/out" 2>/dev/null </dev/null || rc=$?
  else read -ra words <<<"$4"; "$bin" "${words[@]}" > "$WORK/out" 2>/dev/null </dev/null || rc=$?; fi
  cat "$WORK/out"; echo "rc=$rc"
}
same() { check_eq "$1" "$(answer bash "$2" "$3" "$4")" "$(answer rust "$2" "$3" "$4")"; }

echo "-- no folder"
same "list without services" services.sh "list --plain" "services list --plain"

mkdir -p "$sd"
printf 'name = "web"\ntitle = "Web site"\ncontainer = "web"\nport = 80\nnames = ["www", "web"]\nfqdn = ["www.example.org"]\nexposure = "public-ok"\npublic_paths = ["/hook"]\nrequest_headers = ["X-A: 1", "X-B: 2"]\nicon = "mdi-web"\ndescription = "two\\tparts"\n[want]\nreverse-proxy = true\nlocal-proxy = false\ndashboard = true\ndns = true\n' > "$sd/web.toml"
printf 'name = "nas"\nhost = "10.0.0.9"\nport = 5000\nscheme = "https"\nadmin = true\nnames = []\n[want]\nlocal-proxy = true\n' > "$sd/nas.toml"
printf 'name = "web-b"\ncontainer = "web"\nport = 81\nexposure = "never-public"\n' > "$sd/web-b.toml"
printf 'name = "broken"\nport = [\n' > "$sd/broken.toml"
printf 'title = ""\n' > "$sd/bare.toml"
: > "$sd/empty.toml"
printf 'not a service' > "$sd/notes.txt"

echo "-- the two lists of admin targets are the same"
targets=$(python3 -I -c 'import re,sys; s=open(sys.argv[1]).read(); line=re.search(r"^ADMIN_TARGETS = \{(.*)\}$", s, re.M).group(1); print("\n".join("%s %s" % m for m in re.findall(r"\(.([a-z-]+)., (\d+)\)", line)))' "$SCRIPTS/services.py")
kept=$(sed -n '/^const ADMIN_TARGETS/,/^];/p' "$root/rust/hobnix-core/src/ops/net/services/descriptor.rs" | sed -n 's/^ *("\([a-z-]*\)", \([0-9]*\)),$/\1 \2/p')
check_eq "the program lists exactly the targets of services.py" "$(sort <<<"$targets")" "$(sort <<<"$kept")"
check "services.py lists targets" test -n "$targets"
n=0
while read -r ct port; do
  n=$((n + 1))
  printf 'name = "a%s"\ncontainer = "%s"\nport = %s\n' "$n" "$ct" "$port" > "$sd/a$n.toml"
done <<<"$targets"
check_eq "each of them is admin in the program" "$n" "$("$bin" services apps | awk -F'\t' '$1 ~ /^a[0-9]+$/ && $8 == "yes"' | wc -l | tr -d ' ')"

echo "-- the reads"
same "list" services.sh "list --plain" "services list --plain"
same "apps" services.sh apps "services apps"
for name in web nas web-b bare a1; do same "show $name" services.sh "show $name" "services show $name"; done
for name in broken empty nothing ../web; do same "show $name: no service" services.sh "show $name" "services show $name"; done

echo "-- the map"
mkdir -p "$net/eno1/statistics" "$net/eno1/device" "$net/br0/brif/eno1" "$net/br0/statistics" "$net/br-iot/statistics"
printf 1000 >"$net/eno1/statistics/rx_bytes"; printf 2000 >"$net/eno1/statistics/tx_bytes"; printf up >"$net/eno1/operstate"
printf 30 >"$net/br0/statistics/rx_bytes"; printf 40 >"$net/br0/statistics/tx_bytes"; printf 'up\n' >"$net/br0/operstate"
printf 5 >"$net/br-iot/statistics/rx_bytes"
printf '#!/bin/sh\necho "default via 10.0.0.1 dev br0 proto dhcp"\n' >"$WORK/ip"; chmod +x "$WORK/ip"
fake_incus "$WORK/incus" <<'FAKE'
cat <<'JSON'
[{"name":"web","status":"Running","expanded_devices":{"root":{"type":"disk"},"eth0":{"type":"nic","network":"br-iot"}},"state":{"network":{"lo":{"counters":{"bytes_received":9,"bytes_sent":9}},"eth0":{"counters":{"bytes_received":100,"bytes_sent":200}},"eth1":{"counters":{"bytes_received":1,"bytes_sent":2}}}}},
 {"name":"off","status":"Stopped","expanded_devices":{"eth0":{"type":"nic","parent":"nowhere"}},"state":{"network":null}}]
JSON
FAKE
chmod +x "$WORK/incus"
# an empty title: `read` of the script drops the empty field and labels the node with the target; the program takes the name, as meant
check_eq "an empty title: labelled with the name" "bare" "$("$bin" netmap | awk -F'\t' '$1 == "service:bare" { print $4 }')"
rm "$sd/bare.toml"
same "netmap" netmap.sh "" netmap
same "netmap topology" netmap.sh topology "netmap topology"
export HS_INCUS=$WORK/none
printf '#!/bin/sh\nexit 0\n' >"$WORK/ip2"; chmod +x "$WORK/ip2"; export HS_IP=$WORK/ip2
same "netmap without incus and default route" netmap.sh "" netmap

echo "-- the reads that ask the proxy"
rm -rf "$sd"; mkdir -p "$sd" "$WORK/providers/reverse-proxy" "$WORK/state/settings"
export HS_PROVIDER_DIR=$WORK/providers HS_SETTINGS_DIR=$WORK/state/settings HS_ETC_DIR=$WORK/etc HS_VAULT_DIR=$WORK/vault
export HS_CAPABILITIES_FILE=$WORK/capabilities HS_DNS_SH=$WORK/dns.sh HS_CURL=$WORK/curl HS_MACHINE_FILE=$WORK/machine.toml
export HS_INCUS=$WORK/incus P=$WORK/proxy
: > "$WORK/capabilities"; mkdir -p "$P"
fake_incus "$WORK/incus" <<'FAKE'
cat <<'JSON'
[{"name":"web","status":"Running","state":{"network":{"lo":{},"docker0":{"addresses":[{"family":"inet","scope":"global","address":"172.17.0.1"}]},"eth0":{"addresses":[{"family":"inet","scope":"link","address":"169.254.0.1"},{"family":"inet","scope":"global","address":"10.0.0.2"}]}}}},
 {"name":"off","status":"Stopped","state":{"network":null}}]
JSON
FAKE
chmod +x "$WORK/incus"
cat > "$WORK/providers/reverse-proxy/zoraxy.sh" <<'FAKE'
case "$1" in
  info) cat "$P/info" ;;
  list) cat "$P/list" ;;
  owned-list) cat "$P/owned" ;;
  specs) cat "$P/specs" ;;
  check) cat "$P/check" ;;
esac
FAKE
cp "$WORK/providers/reverse-proxy/zoraxy.sh" "$WORK/providers/reverse-proxy/traefik.sh"
printf 'name\tzoraxy\npublic\tyes\ndomains\texample.org\nfeatures\tpaths,auth,headers\nmode\tapi\n' > "$P/info"
printf 'www.example.org\t/\t10.0.0.2:80\t1\nold.example.org\t/\t10.0.0.9:81\t2\n' > "$P/list"
printf 'old.example.org\t/\n' > "$P/owned"
: > "$P/specs"; printf 'differ\t2\t3\n' > "$P/check"
printf 'name = "web"\ntitle = "Web site"\ncontainer = "web"\nport = 80\nfqdn = ["www.example.org"]\nexposure = "public-ok"\nstats = [ {kind="http-json", label="Up time", path="/s", pointer="/n", unit="GB"}, {kind="http-json", label="Streams", path="/k", pointer="", reduce="count", where="/x", secret="stat-web", auth="mediabrowser"}, {kind="http-json", label="Name", path="/t", pointer="/a", format="text"} ]\n[want]\nreverse-proxy = true\nlocal-proxy = true\ndashboard = true\n' > "$sd/web.toml"
printf 'name = "nas"\nhost = "10.0.0.9"\nport = 5000\nscheme = "https"\nnames = []\nstats = [ {kind="http-json", label="N", path="/n", pointer="/n", secret="stat-nas", auth="bearer"}, {kind="http-json", label="F", path="/f", pointer="/v", format="float1"}, {kind="http-json", label="I", path="/i", pointer="/v"} ]\n[want]\nlocal-proxy = true\ndashboard = true\n' > "$sd/nas.toml"
printf 'name = "gone"\ncontainer = "off"\nport = 80\n[want]\ndashboard = true\n' > "$sd/gone.toml"
cat > "$WORK/curl" <<'FAKE'
#!/usr/bin/env bash
out=; url=
while [ $# -gt 0 ]; do [ "$1" = -o ] && { out=$2; shift; }; url=$1; shift; done
case "$url" in
  */s) body='{"n":7}' ;;
  */k) body='[{"x":1},{"x":0},{"x":""},{},{"x":"y"}]' ;;
  */t) body='{"a":"  a long name that goes on and on and on  "}' ;;
  */f) body='{"v":2}' ;;
  */i) body='{"v":-0.5}' ;;
  *) exit 22 ;;
esac
if [ -n "$out" ]; then printf '%s' "$body" > "$out"; else printf '%s' "$body"; fi
FAKE
chmod +x "$WORK/curl"
printf 'Jf8k2Qm9Zx3Lp7Rt\n' > "$WORK/state/stat-web"

proxy_reads() {
  same "$1: plan" services.sh "plan --plain" "services plan --plain"
  same "$1: tiles" services.sh tiles "services tiles"
}
echo "-- no proxy"
proxy_reads "no proxy"
echo nothere > "$WORK/state/settings/reverseProxy"; proxy_reads "no provider"
echo zoraxy > "$WORK/state/settings/reverseProxy"
proxy_reads "zoraxy"
check_out "the tiles are there" "Web site" "$bin" services tiles
check_out "the plan asks the check of the provider" "list different routes .2/3." "$bin" services plan --plain
same "local, gateway off" services.sh "plan --plain --proxy local" "services plan --plain --proxy local"
printf 'siteName = "srv"\n[adDomain]\nrealm = "ad.home.lan"\n' > "$HS_MACHINE_FILE"
printf 'gateway\nad\n' > "$WORK/capabilities"
printf 'printf "web.srv.ad.home.lan\\tA\\t10.9.9.9\\n"\n' > "$HS_DNS_SH"
proxy_reads "gateway on"
printf 'name\ttraefik\npublic\tno\ndomains\tsrv.ad.home.lan\nfeatures\tpaths\nmode\tapi\n' > "$P/info"; : > "$P/list"; : > "$P/check"
same "local plan" services.sh "plan --plain --proxy local" "services plan --plain --proxy local"
proxy_reads "a private proxy"
printf 'name\ttraefik\npublic\tyes\n' > "$P/info"
# the script writes its refusal to the output, the program to the error output
rc=0; said=$("$bin" services plan --plain --proxy local 2>&1) || rc=$?
check_eq "a public local proxy is refused" "1 yes" "$rc $(grep -q 'must never be public' <<<"$said" && echo yes)"
rm "$P/list"
proxy_reads "no routes"

echo "-- the dashboard values"
same "stats" services.sh stats "services stats"
"$bin" services stats 2>/dev/null
rm "$WORK/state/stat-web"; ln -s "$WORK/nowhere" "$WORK/state/stat-nas"
same "stats without keys" services.sh stats "services stats"
printf 'bad key\n' > "$WORK/state/stat-web"
same "stats with a key of another form" services.sh stats "services stats"
finish

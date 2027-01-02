#!/usr/bin/env bash
# hs sys dns list and ports list in the Rust program (ops/net) against the scripts they replace: the same lines and exit codes from a fake
# incus and ss. No root, no network. The instance list is the same server once as csv (the script) and once as JSON (the program).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77);
# CI runs it in the job rust.
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_UNIT
export HS_LANG=en HS_PLAIN=1 HS_CALLER=test LC_ALL=C

B=$WORK/fake; mkdir -p "$B/state"
export HS_STATE_DIR=$B/state HS_HOST_ADDRS="10.10.10.95 192.168.1.5" HS_INCUS=$B/incus HS_SS="bash $B/ss-host" HS_DC=dc1
export HS_MACHINE_FILE=$WORK/machine.toml HS_SITE_NAME_FILE=$WORK/site-name

cat > "$B/ss-host" <<'FAKE'
cat <<'SOCKETS'
tcp   LISTEN 0 128  0.0.0.0:22     0.0.0.0:*  users:(("sshd",pid=1,fd=3))
tcp   LISTEN 0 128  [::]:22        [::]:*     users:(("sshd",pid=1,fd=4))
tcp   LISTEN 0 4096 *:8443         *:*        users:(("incusd",pid=2,fd=5))
tcp   LISTEN 0 10   127.0.0.1:631  0.0.0.0:*
tcp   LISTEN 0 10   0.0.0.0:6379   0.0.0.0:*  users:(("redis-server",pid=3,fd=6))
udp   UNCONN 0 0    0.0.0.0:5353   0.0.0.0:*
udp   UNCONN 0 0    0.0.0.0:40001  0.0.0.0:*
udp   UNCONN 0 0    192.168.1.5%eno1:68 0.0.0.0:*
udp   UNCONN 0 0    127.0.0.53%lo:53 0.0.0.0:*
SOCKETS
FAKE
fake_incus "$B/incus" <<'FAKE'
dir=$(dirname "$0")
case "$1" in
  list) case "$*" in *json*) cat "$dir/list.json" ;; *) cat "$dir/list.csv" ;; esac ;;
  exec)
    ct=$2; shift 3
    case "$1" in
      ss)
        if [ "$ct" = zoraxy ] && [ "$4" = state ]; then cat "$dir/zoraxy-live" 2>/dev/null; exit 0; fi
        [ -f "$dir/ss-$ct" ] || exit 1
        cat "$dir/ss-$ct" ;;
      sh) [ ! -f "$dir/zoraxy-rules" ] || cat "$dir/zoraxy-rules" ;;
      samba-tool) [ -f "$dir/dns" ] || exit 1; cat "$dir/dns" ;;
    esac ;;
esac
FAKE
chmod +x "$B/incus"

: > "$B/list.csv"; records=()
instance() {   # instance <name> <RUNNING|STOPPED> [address...]
  local name=$1 state=$2 csv="" json="" a n=0 word; shift 2
  for a in "$@"; do
    csv+="${csv:+$'\n'}$a (eth$n)"
    json+="${json:+,}\"eth$n\":{\"addresses\":[{\"family\":\"inet6\",\"address\":\"fe80::1\",\"scope\":\"link\"},{\"family\":\"inet\",\"address\":\"$a\",\"scope\":\"global\"}]}"
    n=$((n + 1))
  done
  [ $# -le 1 ] || csv="\"$csv\""
  printf '%s,%s,CONTAINER,%s\n' "$name" "$state" "$csv" >> "$B/list.csv"
  word=Stopped; [ "$state" != RUNNING ] || word=Running
  records+=("{\"name\":\"$name\",\"status\":\"$word\",\"state\":{\"network\":{\"lo\":{\"addresses\":[{\"family\":\"inet\",\"address\":\"127.0.0.1\",\"scope\":\"local\"}]}${json:+,$json}}}}")
  local IFS=,; printf '[%s]\n' "${records[*]}" > "$B/list.json"
}
instance claude-vm RUNNING 10.10.95.45
instance dc1 RUNNING 10.10.95.40
instance docker RUNNING 10.10.95.20 172.17.0.1
instance noss RUNNING 10.10.95.50
instance old STOPPED
instance pelican-panel RUNNING 10.10.95.30
instance webapp RUNNING 10.10.95.22
instance zoraxy RUNNING 10.10.95.11
printf 'tcp LISTEN 0 4096 0.0.0.0:80 0.0.0.0:* users:(("caddy",pid=1,fd=3))\ntcp LISTEN 0 4096 *:8000 *:* users:(("zoraxy",pid=2,fd=3))\n' > "$B/ss-zoraxy"
printf 'tcp LISTEN 0 511 *:80 *:* users:(("node",pid=1,fd=3))\ntcp LISTEN 0 511 *:3333 *:*\n' > "$B/ss-docker"
printf 'tcp LISTEN 0 511 *:8080 *:* users:(("app",pid=1,fd=3))\n' > "$B/ss-webapp"
printf 'tcp LISTEN 0 511 *:80 *:* users:(("nginx",pid=1,fd=3))\n' > "$B/ss-pelican-panel"
printf 'tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:(("sshd",pid=1,fd=3))\n' > "$B/ss-claude-vm"
printf 'udp UNCONN 0 0 0.0.0.0:53 0.0.0.0:*\ntcp LISTEN 0 10 0.0.0.0:50000 0.0.0.0:*\n' > "$B/ss-dc1"

answer() {   # answer <tool> <script> <script args> <program words>: stdout and the exit code
  local rc=0 words
  if [ "$1" = bash ]; then read -ra words <<<"$3"; bash "$SCRIPTS/$2" "${words[@]}" > "$WORK/out" 2>/dev/null </dev/null || rc=$?
  else read -ra words <<<"$4"; "$bin" "${words[@]}" > "$WORK/out" 2>/dev/null </dev/null || rc=$?; fi
  cat "$WORK/out"; echo "rc=$rc"
}
same() {   # same <what> <script> <script args> <program words>
  check_eq "$1" "$(answer bash "$2" "$3" "$4")" "$(answer rust "$2" "$3" "$4")"
}
ports() { same "$1" ports.sh --list "ports --list"; }
dns() { same "$1" dns.sh raw "dns raw"; }
refused() {   # refused <what> <sentence>: exit 1 and no line from both; the script says it on stdout, the program, as every core read, on stderr
  check_eq "$1: the script" "  ✗ $2
rc=1" "$(answer bash dns.sh raw "dns raw")"
  check_eq "$1: the program" "rc=1" "$(answer rust dns.sh raw "dns raw")"
  check_eq "$1: the same sentence" yes "$("$bin" dns raw 2>&1 >/dev/null | grep -qF "$2" && echo yes)"
}

echo "-- ports: the proxy without rules or connections"
ports "listeners only"
echo "-- ports: rules"
rule() { printf '## /conf/proxy/%s.config\n{"RootOrMatchingDomain": "%s", "ActiveOrigins": [{"OriginIpOrDomain": "%s"}]}\n' "$1" "$1" "$2"; }
{ rule a.example 10.10.95.20:80; rule b.example http://10.10.95.22:8080/x; rule c.example 10.10.10.95:8443; rule d.example 10.10.95.30
  rule e.example webapp:8080; rule f.example 10.9.9.9:1; printf '## /conf/proxy/g.config\n{"Domain":"10.10.95.40:389"}\n'; } > "$B/zoraxy-rules"
ports "rules with every verdict"
check_out "an admin interface behind the proxy is WARN" "proxy	docker	tcp	80	a.example	rules	WARN	Arcane" "$bin" ports --list
echo "-- ports: the files of the state folder"
printf 'host 6379\nwebapp 8000-9000\ndocker   3333\nnot-read 1' > "$B/state/ports-expected"
printf 'web* 8080 The app admin\nhost 6379 Redis itself info\ndocker 3333 Left over warn\n' > "$B/state/ports-admin"
ports "expected and admin lists"
rm "$B/state/ports-expected" "$B/state/ports-admin"
echo "-- ports: live connections when no rule can be read"
rm "$B/zoraxy-rules"
printf '0 0 10.10.95.11:45000 10.10.95.22:8080\n0 0 10.10.95.11:45001 10.10.95.22:8080\n0 0 10.10.95.11:80 192.168.1.9:51000\n0 0 10.10.95.11:45002 10.10.95.20:80\n' > "$B/zoraxy-live"
ports "live targets"
echo "-- ports: nothing runs"
: > "$B/list.csv"; printf '[]\n' > "$B/list.json"
ports "the server alone"

echo "-- dns"
printf 'language = "en"\n' > "$HS_MACHINE_FILE"; printf 'hobnix\n' > "$HS_SITE_NAME_FILE"
refused "no domain" "There is no domain (adDomain) in machine.toml, so there is no DNS to put names into."
printf 'adDomain = { realm = "AD.HOME.LAN", workgroup = "HOME" }\n' > "$HS_MACHINE_FILE"
dns "the controller cannot be asked"
printf '  Name=, Records=1, Children=0\n    A: 10.0.0.1 (flags=f0, serial=1, ttl=900)\n  Name=web, Records=2, Children=0\n    CNAME: host.ad.home.lan. (flags=f0)\n    TXT: x\n  Name=a-b, Records=1, Children=0\n    A: 10.0.0.2 (flags=f0)\n' > "$B/dns"
dns "records of the site"
check_eq "three records" 3 "$("$bin" dns raw | wc -l | tr -d ' ')"
printf 'No/Good\n' > "$HS_SITE_NAME_FILE"; refused "a site name that is no DNS name" "siteName 'no/good' is not a name for DNS (letters, digits, hyphen). Set siteName in machine.toml."
finish

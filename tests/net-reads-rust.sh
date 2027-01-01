#!/usr/bin/env bash
# hs sys net nics, net check and netmap counters in the Rust program (ops/net) against the scripts they replace: the same lines and exit
# codes from a fake /sys/class/net, ip, getent and incus. The program starts tools with an empty environment, so the fakes hold their paths. No root. Needs HOBNIX_BIN or a built rust/target.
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

B=$WORK/bin; F=$WORK/fake; NET=$WORK/net; mkdir -p "$B" "$F"
cat > "$B/ip" <<X
#!/bin/sh
case "\$*" in
  *"addr show dev "*) cat "$F/addr-dev" 2>/dev/null ;;
  *"addr show"*) cat "$F/addr" 2>/dev/null ;;
  *"route show"*) cat "$F/route" 2>/dev/null ;;
esac
exit 0
X
cat > "$B/getent" <<X
#!/bin/sh
[ -f "$F/dns" ] || exit 2
cat "$F/dns"
X
cat > "$B/incus" <<X
#!/bin/sh
[ "\$1" = query ] && [ -f "$F/instances" ] || exit 1
cat "$F/instances"
X
chmod +x "$B"/*
export PATH="$B:$PATH" HS_SYS_NET=$NET HS_NET_DIR=$NET HS_IP=$B/ip HS_INCUS=$B/incus HS_NETCHECK_NOW=1800000000
export HS_MACHINE_FILE=$WORK/machine.toml

card() {   # card <name> <carrier 0|1> [wireless]
  mkdir -p "$NET/$1/device" "$NET/$1/statistics"; printf '%s\n' "$2" > "$NET/$1/carrier"
  printf 'aa:bb:cc:00:00:%02d\n' "${#1}" > "$NET/$1/address"
  printf '100\n' > "$NET/$1/statistics/rx_bytes"; printf '200\n' > "$NET/$1/statistics/tx_bytes"
  [ -z "${3:-}" ] || mkdir -p "$NET/$1/wireless"
}
answer() {   # answer <tool> <script> <word> <args...>: stdout and the exit code
  local tool=$1 script=$2 word=$3 rc=0; shift 3
  if [ "$tool" = bash ]; then bash "$SCRIPTS/$script" "$@" > "$WORK/out" 2>/dev/null </dev/null || rc=$?
  else "$bin" "$word" "$@" > "$WORK/out" 2>/dev/null </dev/null || rc=$?; fi
  cat "$WORK/out"; echo "rc=$rc"
}
same() {   # same <what>: all three reads
  check_eq "$1: nics" "$(answer bash net-nics.sh net-nics --list)" "$(answer rust net-nics.sh net-nics --list)"
  check_eq "$1: check" "$(answer bash net-check.sh net-check --list)" "$(answer rust net-check.sh net-check --list)"
  check_eq "$1: counters" "$(answer bash netmap-counters.sh netmap-counters)" "$(answer rust netmap-counters.sh netmap-counters)"
}

echo "-- nothing there"
mkdir -p "$NET"
same "no card, no route, no incus"

echo "-- a working server"
card eth0 1; card enp3s0 0
mkdir -p "$NET/br0/brif/eth0" "$NET/br0/statistics" "$NET/br-iot/statistics"
printf '7\n' > "$NET/br0/statistics/rx_bytes"; printf '8\n' > "$NET/br0/statistics/tx_bytes"
printf '5\n' > "$NET/br-iot/statistics/rx_bytes"
printf '3: br0    inet 192.168.1.5/24 brd 192.168.1.255 scope global dynamic br0\n' > "$F/addr-dev"
printf '9: incusbr0    inet 10.0.0.1/24 scope global incusbr0\n' > "$F/addr"
printf 'default via 192.168.1.1 dev br0 proto dhcp src 192.168.1.5 metric 100\n' > "$F/route"
printf '140.82.121.3    github.com\n' > "$F/dns"
printf 'nic = "eth0"\n' > "$HS_MACHINE_FILE"
cat > "$F/instances" <<'X'
[{"name":"web","state":{"network":{"lo":{"counters":{"bytes_received":9,"bytes_sent":9}},"eth0":{"counters":{"bytes_received":100,"bytes_sent":200}},"eth1":{"counters":{"bytes_received":1,"bytes_sent":2}}}}},
 {"name":"off","state":{"network":null}},{"name":"bare"}]
X
same "cards, a bridge with a port, instances"
check_out "the configured card comes first" "eth0	up" "$bin" net-nics --list

echo "-- one failure after another"
rm "$F/dns"; same "no name resolution"
printf 'default dev br0\n' > "$F/route"; same "a route without a gateway"
rm "$F/route"; same "no route"
rm "$F/addr" "$F/addr-dev"; same "no address"
echo 0 > "$NET/eth0/carrier"; same "no cable"
rm -rf "$NET/eth0" "$NET/enp3s0"; card wlan0 1 wireless; same "only a wireless card"
HS_NETCHECK_NOW=0; same "a wrong clock"
HS_NETCHECK_NOW=soon; same "a clock that is no number"

echo "-- through the dispatcher, without the program"
if command -v hobnix >/dev/null 2>&1; then skip "a hobnix on PATH: the fallback is not reached"
else
  for row in "net nics" "net check" "netmap counters"; do
    direct=$(env HOBNIX_BIN="$bin" bash "$SCRIPTS/lib/hs.sh" sys $row 2>/dev/null </dev/null; echo "rc=$?")
    check_eq "hs sys $row runs its script" "$direct" "$(env -u HOBNIX_BIN bash "$SCRIPTS/lib/hs.sh" sys $row 2>/dev/null </dev/null; echo "rc=$?")"
  done
fi
echo "-- usage"
for tool in net-nics net-check; do
  rc=0; "$bin" "$tool" >/dev/null 2>&1 || rc=$?; check_eq "$tool without --list is refused" 1 "$rc"
done
finish

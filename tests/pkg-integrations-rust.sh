#!/usr/bin/env bash
# hs sys pkg integrations [<name>]: the Rust operation (hobnix_core::ops "pkg integrations", `hobnix pkg --integrations`) and
# `pkg.sh --integrations` side by side, on the same packages, service records and fake incus. The contract is stdout and the exit code.
# Not compared: the text on stderr. A key file lies below /var/lib/hs, which a test does not write: the states ok and locked are
# covered by the unit tests of the operation. The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix; without one or off Linux
# the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "${CARGO_TARGET_DIR:-$root/rust/target}/debug/hobnix" "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
have python3 || { skip "needs python3"; finish; exit 0; }
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_DC HS_MACHINE_FILE HS_REGISTRY HS_NIXOS_DIR HS_INTEGRATIONS_STRICT
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
export HS_STATE_DIR=$WORK/state HS_PACKAGES_ROOT=$WORK/tree HS_SCRIPTS=$root/scripts HS_SETTINGS_DIR=$WORK/settings
export HS_RECIPES_DIR=$WORK/recipes HS_CAPABILITIES_FILE=$WORK/etc-capabilities HS_ETC_DIR=$WORK/etc HS_SERVICES_DIR=$WORK/services.d
export HS_MACHINE_FILE=$WORK/machine.toml
current=$HS_STATE_DIR/packages/current
mkdir -p "$current" "$HS_PACKAGES_ROOT" "$HS_SETTINGS_DIR" "$HS_RECIPES_DIR" "$HS_SERVICES_DIR" "$HS_ETC_DIR" "$WORK/bin"
: > "$HS_MACHINE_FILE"

cat > "$WORK/instances" <<'JSON'
[{"name":"radarr","type":"container","status":"Running","expanded_devices":{"eth0":{"type":"nic"}},
  "expanded_config":{"volatile.eth0.hwaddr":"00:16:3E:00:00:01"},
  "state":{"network":{"docker0":{"hwaddr":"00:16:3e:00:00:01","addresses":[{"address":"172.17.0.1","scope":"global"}]},
    "enp5s0":{"hwaddr":"00:16:3e:00:00:01","addresses":[{"address":"192.168.1.20","scope":"global"},{"address":"fe80::1","scope":"link"}]}}}},
 {"name":"v6only","type":"container","status":"Running","expanded_devices":{"eth0":{"type":"nic","hwaddr":"00:16:3e:00:00:02"}},
  "state":{"network":{"eth0":{"hwaddr":"00:16:3e:00:00:02","addresses":[{"address":"fd00::20","scope":"global"}]}}}},
 {"name":"off","type":"container","status":"Stopped","expanded_devices":{"eth0":{"type":"nic"}},"expanded_config":{},"state":null}]
JSON
fake_incus "$WORK/bin/incus" <<FAKE
case "\$*" in
  "list -f csv -c n"|"list -c n -f csv") printf 'radarr\nv6only\noff\n' ;;
  "list -f csv -c ns"|"list -c ns -f csv") printf 'radarr,RUNNING\nv6only,RUNNING\noff,STOPPED\n' ;;
  "list -f json"|"list --format json") cat "$WORK/instances" ;;
  *) exit 3 ;;
esac
FAKE
export PATH=$WORK/bin:$PATH HS_INCUS=$WORK/bin/incus

recipe() {   # recipe <name> <container> <package.toml lines, %b>: an installed app (its container is in the list)
  mkdir -p "$HS_RECIPES_DIR/$1" "$current/$1"
  printf '# recipe: %s\nct=${RECIPE_NAME:-%s}\n' "$1" "$2" > "$HS_RECIPES_DIR/$1/run.sh"
  printf 'name = "%s"\nversion = "1.0.0"\nkind = "recipe"\n%b' "$1" "$3" > "$current/$1/package.toml"
}
part() {   # part <name> <package.toml lines, %b>: an extension that is there, on or off
  mkdir -p "$current/$1"
  printf 'title = "%s"\nextension = true\n' "$1" > "$current/$1/capability.toml"
  printf 'name = "%s"\nversion = "1.0.0"\nkind = "extension"\n%b' "$1" "$2" > "$current/$1/package.toml"
}
service() { printf '%b' "$2" > "$HS_SERVICES_DIR/$1.toml"; }
same() {   # same <what> [name]
  local a b what=$1; shift
  a=$(bash "$root/scripts/pkg.sh" --integrations "$@" 2>/dev/null </dev/null; echo "rc=$?")
  b=$("$bin" pkg --integrations "$@" 2>/dev/null </dev/null; echo "rc=$?")
  check_eq "$what" "$a" "$b"
  [ "$a" = "$b" ] || { printf '%s\n--\n%s\n' "$a" "$b" | head -30; }
}
row() {   # row <what> <pattern>: the Rust output has a line that matches
  check_out "$1" "$2" "$bin" pkg --integrations
}
tab=$'\t'

# the folders no package may offer a key from are written twice, in the script and in the operation
check "both know the same reserved folders" python3 -I - "$root/scripts/lib" "$root/rust/hobnix-core/src/ops/pkg/integrations/offer.rs" <<'PY'
import re, sys
sys.path.insert(0, sys.argv[1])
import pkg_integrations as script
source = open(sys.argv[2], encoding="utf-8").read()
def words(name):
    return re.findall(r'"([^"]*)"', re.search(r"const %s: &\[&str\] = &\[(.*?)\];" % name, source, re.S).group(1))
assert set(words("RESERVED")) == script.RESERVED, "RESERVED differs"
assert words("RESERVED_PREFIXES") == list(script.RESERVED_PREFIXES), "RESERVED_PREFIXES differs"
PY

same "no package offers anything"

recipe radarr radarr '[integrations.media]\napi_url = "http://{host}:{port}/api"\nkey_file = "/var/lib/hs/radarr/api-key"\nkey_header = "X-Key"\nzeta = "z z"\nalpha = ""\n[integrations.calendar]\napi_url = "https://x.example:8443"\n'
service radarr 'port = 7878\ncontainer = "radarr"\n'
recipe v6 v6only '[integrations.media]\napi_url = "http://{host}/"\nkey_file = "/var/lib/hs/stat-v6"\n'
service v6 'container = "v6only"\n'
recipe stopped off '[integrations.media]\napi_url = "http://{host}:1"\n'
service stopped 'container = "off"\n'
recipe noport radarr '[integrations.media]\napi_url = "http://x:{port}"\n'
service noport 'port = "80"\n'
recipe partial radarr '[integrations.media]\napi_url = "http://{host}.example.org"\n'
service partial 'container = "radarr"\n'
recipe norecord radarr '[integrations.media]\napi_url = "http://{host}"\n[integrations.plain]\n'
recipe absent nothing '[integrations.media]\napi_url = "http://x"\n'
part helper '[integrations.media]\napi_url = "http://y"\n'
part sleeping '[integrations.media]\napi_url = "http://z"\n'
printf 'helper\n' > "$HS_CAPABILITIES_FILE"

same "installed recipes and parts that are on"
same "one integration" media
same "an unknown integration" nosuch
same "an empty name is all" ""
row "the host and port are filled" "^radarr${tab}media${tab}recipe${tab}http://192[.]168[.]1[.]20:7878/api${tab}missing${tab}alpha=,zeta=z z${tab}X-Key\$"
row "an IPv6 address is bracketed" "^v6${tab}media${tab}recipe${tab}http://\\[fd00::20\\]/${tab}"
row "a stopped instance has no address" "^stopped${tab}media${tab}recipe${tab}-${tab}"
check "a recipe that is not there offers nothing" bash -c "! '$bin' pkg --integrations | grep -q '^absent'"
check "a part that is off offers nothing" bash -c "! '$bin' pkg --integrations | grep -q '^sleeping'"

echo "-- what is refused"
n=0
for block in 'api_url = "ftp://x"' 'api_url = "http://x y"' 'api_url = "http://{user}@x"' 'api_url = "http://x/\\n"' 'key_file = "/etc/shadow"' \
  'key_file = "/var/lib/hs/vault/key"' 'key_file = "/var/lib/hs/other/key"' 'key_file = "/var/lib/hs/bad1/../x/key"' 'key_header = "a b"' \
  'note = "a,b"' 'note = "a\\n"' 'Note = "a"' 'note = 3' 'api_url = 3'; do
  n=$((n + 1))
  recipe "bad$n" radarr "[integrations.media]\n$block\n"
done
recipe badname radarr '[integrations."Media"]\n'
recipe oneofmany radarr '[integrations.fine]\napi_url = "http://x"\n[integrations.wrong]\napi_url = "no"\n'
recipe notable radarr 'integrations = "x"\n'
mkdir -p "$current/misnamed"; printf 'name = "radarr"\nversion = "1.0.0"\nkind = "recipe"\n[integrations.stolen]\napi_url = "http://x"\n' > "$current/misnamed/package.toml"
same "a wrong block drops the package, a wrong folder name too"
check "no refused package is listed" bash -c "! '$bin' pkg --integrations | grep -Eq '^(bad|oneofmany|notable|misnamed)'"

finish

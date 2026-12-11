#!/usr/bin/env bash
# The units of the web interface (web-units.nix, #1429 step 4): both Nix configurations import the shared file; evaluated with stand-in
# packages, hobnix-web runs as the user hobnix-web with the hardening of ADR 0037 rule 12 and no capability at port 8480 (one at port 80),
# hs-web listens on the legacy socket, the path unit watches the three settings. The evaluation needs nix-instantiate and <nixpkgs>.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"

echo "-- both configurations use the shared units"
check "configuration.nix and install.nix import web-units.nix" bash -c "grep -q 'import ./web-units.nix' '$ROOT/configuration.nix' && grep -q 'import ./web-units.nix' '$ROOT/install.nix'"
check "no hs-web unit is defined outside web-units.nix" bash -c "! grep -q 'systemd.services.hs-web = ' '$ROOT/configuration.nix' '$ROOT/install.nix'"
check "configuration.nix gives the daemon's web socket to every system with hobnixd" grep -q 'daemon = !isEdge;' "$ROOT/configuration.nix"
check "the group of hobnix-web may enter hobnixd's runtime folder" grep -q 'RuntimeDirectoryMode = "0750";' "$ROOT/configuration.nix"
check "hobnixd sees the home folders as hs-web does (no ProtectHome)" bash -c "! sed -n '/systemd.services.hobnixd = /,/^  };/p' '$ROOT/configuration.nix' | grep -q ProtectHome"
check "tailscale serve starts after hobnix-web" grep -q 'after = \[ "hobnix-web.service"' "$ROOT/capabilities/tailscale/module.nix"

if ! have nix-instantiate || ! nix-instantiate --eval -E '(import <nixpkgs> {}).lib.version' >/dev/null 2>&1; then
  skip "the evaluation needs nix-instantiate and <nixpkgs>"; finish; exit 0
fi

# units <port> [<more arguments>]: the config of web-units.nix as JSON, with stand-ins for the packages
units() {
  nix-instantiate --eval --strict --json -E "
    let lib = (import <nixpkgs> {}).lib;
        m = import $ROOT/web-units.nix {
          inherit lib; pkgs = { python3 = \"/py\"; systemd = \"/sd\"; }; hobnix = \"/hobnix\"; hsWeb = \"/web\"; scripts = \"/scripts\";
          webUi = true; webPort = $1; network = { HS_WEB_BIND = \"\"; HS_WEB_SECURE = \"\"; HS_WEB_TRUST_PROXY = \"\"; };
          signin = { HS_WEB_LOCAL_USER = \"adminuser\"; HS_WEB_WORKGROUP = \"HOME\"; }; legacyEnvironment = { HS_MACHINE_CACHE = \"/mc\"; };
          legacyPath = [ \"/sw\" ]; ${2:-}
        };
    in m.config.content" 2>&1
}
# get <json> <python expression on u>
get() { python3 -c 'import json, sys; u = json.loads(sys.argv[1]); print(eval(sys.argv[2]))' "$1" "$2" 2>&1; }

echo "-- evaluated at port 8480"
u=$(units 8480)
check_eq "it evaluates" "dict" "$(get "$u" 'type(u).__name__')"
w='u["systemd"]["services"]["hobnix-web"]'
check_eq "hobnix-web runs as hobnix-web" "hobnix-web hobnix-web" "$(get "$u" "${w}['serviceConfig']['User'] + ' ' + ${w}['serviceConfig']['Group']")"
check_eq "root writes the start file first, the web role runs hobnixd web" "+/hobnix/bin/hobnixd web-values|/hobnix/bin/hobnixd web" \
  "$(get "$u" "${w}['serviceConfig']['ExecStartPre'] + '|' + ${w}['serviceConfig']['ExecStart']")"
check_eq "no capability at port 8480" "''|False" "$(get "$u" "repr(${w}['serviceConfig']['CapabilityBoundingSet']) + '|' + str('AmbientCapabilities' in ${w}['serviceConfig'])")"
check_eq "the hardening of rule 12" "True True strict True True True AF_UNIX AF_INET AF_INET6 ['@system-service'] True ['-/var/lib/hs', '-/etc/hs', '-/etc/nixos']" \
  "$(get "$u" "' '.join(str(${w}['serviceConfig'][k]) for k in ['NoNewPrivileges', 'ProtectHome', 'ProtectSystem', 'PrivateTmp', 'PrivateDevices', 'MemoryDenyWriteExecute', 'RestrictAddressFamilies', 'SystemCallFilter', 'LockPersonality', 'InaccessiblePaths'])")"
check_eq "the runtime folder is 0750, the files in it 0077" "hobnix-web 0750 0077" \
  "$(get "$u" "' '.join(${w}['serviceConfig'][k] for k in ['RuntimeDirectory', 'RuntimeDirectoryMode', 'UMask'])")"
check_eq "the web role knows the port, the legacy socket and the start file" "8480 /run/hs-web-legacy/legacy.sock /run/hobnix-web/start.json /web" \
  "$(get "$u" "' '.join(${w}['environment'][k] for k in ['HS_WEB_PORT', 'HS_WEB_LEGACY_SOCKET', 'HS_WEB_START_FILE', 'HS_WEB_ROOT'])")"
check_eq "it starts after hs-web" "True True" "$(get "$u" "str('hs-web.service' in ${w}['after']) + ' ' + str('hs-web.service' in ${w}['wants'])")"
p='u["systemd"]["services"]["hs-web"]'
check_eq "hs-web listens on the legacy socket, as root" "/run/hs-web-legacy/legacy.sock False 0700" \
  "$(get "$u" "${p}['environment']['HS_WEB_LEGACY_SOCKET'] + ' ' + str('User' in ${p}['serviceConfig']) + ' ' + ${p}['serviceConfig']['RuntimeDirectoryMode']")"
check_eq "the legacy socket's folder" "['d /run/hs-web-legacy 0750 root hobnix-web -']" "$(get "$u" 'u["systemd"]["tmpfiles"]["rules"]')"
check_eq "the user and the group" "True hobnix-web True" \
  "$(get "$u" 'str(u["users"]["users"]["hobnix-web"]["isSystemUser"]) + " " + u["users"]["users"]["hobnix-web"]["group"] + " " + str("hobnix-web" in u["users"]["groups"])')"
check_eq "the path unit watches the three settings" \
  "['/var/lib/hs/settings/hostName', '/var/lib/hs/settings/webAllowedHosts', '/var/lib/hs/settings/webRustRoutes']" \
  "$(get "$u" 'u["systemd"]["paths"]["hobnix-web-values"]["pathConfig"]["PathChanged"]')"
# the hobnixd settings are a lib.mkIf; the module system drops them when the condition is false
check_eq "without the daemon no hobnixd settings, hobnix-web does not wait for it" "False False"   "$(get "$u" "str(u['systemd']['services']['hobnixd']['condition']) + ' ' + str('hobnixd.service' in ${w}['after'] + ${w}['wants'])")"
check_eq "without the daemon no route group is in Rust by default" "''" "$(get "$u" "repr(${w}['environment']['HS_WEB_RUST_ROUTES_DEFAULT'])")"
check_out "and restarts hobnix-web" "try-restart hobnix-web.service" get "$u" 'u["systemd"]["services"]["hobnix-web-values"]["serviceConfig"]["ExecStart"]'

echo "-- evaluated with the daemon"
u=$(units 8480 "daemon = true;")
d='u["systemd"]["services"]["hobnixd"]["content"]'
check_eq "the hobnixd settings apply" "True" "$(get "$u" 'str(u["systemd"]["services"]["hobnixd"]["condition"])')"
check_eq "the skeleton group is in Rust while webRustRoutes is not set" "skeleton" "$(get "$u" "${w}['environment']['HS_WEB_RUST_ROUTES_DEFAULT']")"
check_eq "hobnixd opens the web socket with the sign-in values" "/run/hobnixd/web.sock HOME  adminuser" \
  "$(get "$u" "' '.join(${d}['environment'][k] for k in ['HS_WEB_DAEMON_SOCKET', 'HS_WEB_WORKGROUP', 'HS_WEB_REALM', 'HS_WEB_LOCAL_USER'])")"
check_eq "hobnixd has every sign-in value and the machine cache of hs-web, not its caller unit-wide" "True /mc False" "$(get "$u" "str(all(${d}['environment'].get(k) == v for k, v in ${p}['environment'].items() if k.startswith('HS_WEB_') and k not in ('HS_WEB_PORT', 'HS_WEB_ROOT', 'HS_WEB_LEGACY_SOCKET', 'HS_WEB_BIND', 'HS_WEB_SECURE', 'HS_WEB_TRUST_PROXY', 'HS_WEB_UNLOCK_IN_UNIT'))) + ' ' + ${d}['environment']['HS_MACHINE_CACHE'] + ' ' + str('HS_CALLER' in ${d}['environment'])")"
check_eq "both read the same session, first-run and lock files" "/run/hs-web/sessions.json /var/lib/hs/first-run.json /run/hs/storage-locked"   "$(get "$u" "' '.join(${d}['environment'][k] for k in ['HS_WEB_SESSION_FILE', 'HS_FIRST_RUN_FILE', 'HS_LOCKED_MARKER'])")"
check_eq "hobnixd finds ntlm_auth and wbinfo on the PATH of hs-web" "['/sw']" "$(get "$u" "str(${d}['path'])")"
check_eq "hobnixd starts before hobnix-web, which wants it" "['hobnix-web.service'] True True" \
  "$(get "$u" "str(${d}['before']) + ' ' + str('hobnixd.service' in ${w}['after']) + ' ' + str('hobnixd.service' in ${w}['wants'])")"

echo "-- evaluated at port 80"
u=$(units 80)
check_eq "only a port below 1024 gets the one capability" "CAP_NET_BIND_SERVICE CAP_NET_BIND_SERVICE" \
  "$(get "$u" "${w}['serviceConfig']['CapabilityBoundingSet'] + ' ' + ${w}['serviceConfig']['AmbientCapabilities']")"
finish

#!/usr/bin/env bash
# hs sys gateway status|routes|certs|health in the Rust program (ops/net/gateway.rs) against scripts/gateway.sh: the same lines from fake
# route files, ports, resolver, certificates and answers. No root, no network.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77);
# CI runs it in the job rust.
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_UNIT
export HS_LANG=en HS_PLAIN=1 HS_CALLER=test LC_ALL=C TZ=UTC

B=$WORK/fake; r=$WORK/gw/routes; mkdir -p "$B/bin" "$r" "$WORK/etc" "$WORK/settings"
export HS_GATEWAY_DIR=$WORK/gw HS_ETC_DIR=$WORK/etc HS_SETTINGS_DIR=$WORK/settings HS_STATE_DIR=$WORK/state
export HS_MACHINE_FILE=$WORK/machine.toml HS_SITE_NAME_FILE=$WORK/site-name HS_HOST_IP=10.0.0.5
export HS_GATEWAY_UNIT_STATE=$WORK/unit HS_GATEWAY_LISTENERS=$WORK/listeners HS_GATEWAY_RESOLVE=$B/resolve
export HS_GATEWAY_CURL=$B/code HS_GATEWAY_JOURNAL=$WORK/journal PATH="$B/bin:$PATH"

printf '#!/usr/bin/env bash\ncase "$1" in gone.*) ;; hs-check-*) cat "%s/wildcard" 2>/dev/null ;; *) echo "10.0.0.5 STREAM" ;; esac\n' "$WORK" > "$B/resolve"
printf '#!/usr/bin/env bash\nh=${1#https://}; cat "%s/code-${h%%/}" 2>/dev/null || printf 000\n' "$WORK" > "$B/code"
# openssl: s_client hands on the host name, x509 answers what the test put down for it
cat > "$B/bin/openssl" <<FAKE
#!/usr/bin/env bash
if [ "\$1" = s_client ]; then while [ \$# -gt 0 ]; do [ "\$1" != -servername ] || echo "\$2"; shift; done
else IFS= read -r h; cat "$WORK/cert-\$h" 2>/dev/null; fi
FAKE
chmod +x "$B/resolve" "$B/code" "$B/bin/openssl"

answer() {   # answer <bash|rust> <flag>
  local rc=0
  if [ "$1" = bash ]; then bash "$SCRIPTS/gateway.sh" "$2" > "$WORK/out" 2>/dev/null </dev/null || rc=$?
  else "$bin" gateway "$2" > "$WORK/out" 2>/dev/null </dev/null || rc=$?; fi
  # the script lists the passthrough files in the order of the disk, the program by name
  if [ "$2" = --routes ]; then sort "$WORK/out"; else cat "$WORK/out"; fi
  echo "rc=$rc"
}
same() { check_eq "$1: $2" "$(answer bash "$2")" "$(answer rust "$2")"; }
all() { local f; for f in --status --routes --certs --health; do same "$1" "$f"; done; }

echo "-- a server with nothing set up"
all "empty"

echo "-- a working gateway"
printf 'webUi = true\nwebPort = 8481\nadDomain = { realm = "AD.HOME.LAN" }\n' > "$HS_MACHINE_FILE"; printf 'hobnix\n' > "$HS_SITE_NAME_FILE"
printf 'active\n' > "$WORK/unit"; printf '10.0.0.5 STREAM\n' > "$WORK/wildcard"
printf 'https=8443\nhttp=8081\ntunnel=8082\nacme=production\n' > "$WORK/etc/gateway-public"
printf 'traefik-public\n' > "$WORK/settings/reverseProxy"
printf 'LISTEN 0 1 0.0.0.0:80 0.0.0.0:* users:(("traefik",pid=1,fd=3))\nLISTEN 0 1 *:8443 *:* users:(("traefik",pid=1,fd=4))\n' > "$WORK/listeners"
printf '# hs-gateway local v1 host=web.hobnix.ad.home.lan\n# route path=/ target=10.0.0.20:80\n# route path=/api target=https://10.0.0.21:443\nx: y\n' > "$r/local-web.yml"
printf '# hs-gateway local v1 host=Bad_Host\n# route path=/ target=10.0.0.20:80\n' > "$r/local-bad.yml"
printf '# hs-gateway local v1 host=b.lan\n# route path=/ target=nowhere\n' > "$r/local-badtarget.yml"
printf '# hs-gateway public v1 host=a.example.org mode=tunnel,direct\n# spec route web / 10.0.0.20:80\n# spec auth web 10.0.0.30:9000\n# spec reqh web X-A a value with blanks\n' > "$r/pub-a.yml"
printf '# hs-gateway public v1 host=b.example.org mode=direct\n# spec route web2 / 10.0.0.22:80\n' > "$r/pub-b.yml"
printf '# hs-gateway public v1 host=c.example.org\n# spec route web3 /x 10.0.0.23:80\n' > "$r/pub-c.yml"
printf '# hs-gateway public v1 host=d.example.org mode=direct,tunnel\n# spec route w / 10.0.0.1:80\n' > "$r/pub-d.yml"
printf '# hs-gateway public v1 host=e.example.org\n# spec route w / https://10.0.0.1:80\n' > "$r/pub-e.yml"
printf '# hs-gateway passthrough v1 domain=pass.example.org address=10.0.0.40 https=443\n' > "$r/pt-one.yml"
printf '# hs-gateway passthrough v1\n' > "$r/pt-two.yml"
: > "$r/00-hs-base.yml"; : > "$r/mine.yml"; : > "$r/.hidden"
cert() { printf 'issuer=C = US, O = %s\nnotAfter=%s\n' "$2" "$3" > "$WORK/cert-$1"; }
later=$(date -u -d '+80 days' '+%b %e %H:%M:%S %Y GMT'); soon=$(date -u -d '+5 days' '+%b %e %H:%M:%S %Y GMT')
cert a.example.org "Let's Encrypt" "$later"; cert b.example.org "Let's Encrypt" "$later"
printf 200 > "$WORK/code-a.example.org"
all "working, a login missing"
check_eq "six health lines" 6 "$("$bin" gateway --health | wc -l | tr -d ' ')"
printf 302 > "$WORK/code-a.example.org"; same "login asked" --health
printf 530 > "$WORK/code-a.example.org"; same "the tunnel is down" --health
printf 500 > "$WORK/code-a.example.org"; same "a server error" --health
rm "$WORK/code-a.example.org"; same "no answer" --health
cert b.example.org "Let's Encrypt" "$soon"; same "a certificate runs out" --health
cert b.example.org "(STAGING) Fake" "$later"; all "a staging certificate"
cert b.example.org "TRAEFIK DEFAULT CERT" "$later"; same "the default certificate" --health
printf 'x\n2027 ACME error: unable to obtain\tcertificate\nfine\n' > "$WORK/journal"; same "with the ACME error" --health
rm "$WORK/cert-b.example.org"; all "no certificate"

echo "-- trouble"
printf 'failed\n' > "$WORK/unit"; same "the unit failed" --health
printf 'active\n' > "$WORK/unit"
printf 'LISTEN 0 1 0.0.0.0:80 0.0.0.0:* users:(("nginx",pid=9,fd=3))\nLISTEN 0 1 0.0.0.0:8082 0.0.0.0:*\n' > "$WORK/listeners"
all "a port is held"
printf '10.9.9.9 STREAM\n' > "$WORK/wildcard"; all "the wildcard points elsewhere"
rm "$WORK/wildcard"; all "no wildcard record"
printf '# hs-gateway public v1 host=gone.example.org mode=direct\n# spec route g / 10.0.0.50:80\n' > "$r/pub-g.yml"; same "a host does not resolve" --health
printf 'zoraxy\n' > "$WORK/settings/reverseProxy"; all "public routes by zoraxy"
finish

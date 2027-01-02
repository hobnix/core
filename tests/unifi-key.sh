#!/usr/bin/env bash
# scripts/unifi.sh hands the router's API key to curl without putting it into an argument, where every process of the server could read it.
# A fake curl notes its arguments and takes the header from the file it is given. No root, no network.
root=$(cd "$(dirname "$0")/.." && pwd)
command -v jq >/dev/null 2>&1 || { echo "  skip  needs jq"; exit 77; }
[ -r /dev/fd/0 ] || { echo "  skip  needs /dev/fd"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
export HS_LANG=en HS_PLAIN=1 LC_ALL=C

B=$WORK/fake; mkdir -p "$B/state" "$B/bin"
export HS_STATE_DIR=$B/state PATH="$B/bin:$PATH"
KEY='k3y-"quoted"\and-secret'
printf 'https://10.10.10.1\n%s\n' "$KEY" > "$B/state/unifi"

cat > "$B/bin/curl" <<'FAKE'
#!/usr/bin/env bash
dir=$(dirname "$0")/..
printf '%s\n' "$*" >> "$dir/argv"
while [ $# -gt 0 ]; do
  case "$1" in -H) case "$2" in @*) IFS= read -r header < "${2#@}"; printf '%s\n' "$header" > "$dir/header" ;; esac; shift ;; esac
  shift
done
printf '{"data": []}\n200'
FAKE
chmod +x "$B/bin/curl"

rc=0; bash "$SCRIPTS/unifi.sh" networks >/dev/null 2>&1 </dev/null || rc=$?
check_eq "the command works" 0 "$rc"
check_eq "the router got the key" "X-API-KEY: $KEY" "$(cat "$B/header" 2>/dev/null)"
check_eq "the key is in no argument" 0 "$(grep -cF 'k3y-' "$B/argv")"
finish

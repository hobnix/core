#!/usr/bin/env bash
# Dev tool (not an `hs` command), #1431 step 0: record what the web server of this server answers today, for the characterization tests
# (tests/web-p6-fixtures.py). Run it on a real server; it only reads: the reads without arguments, POST /api/plan (never /api/start), the
# event stream for a while, the live routes and a few refusals. It asks for an API token (`hs token create`, any role) and gives it to the
# recorder on stdin. Nothing that looks like a token or a session id is written. Check the files before you commit them: they hold the
# names of this server (instances, shares, users).
#   scripts/dev/web-p6-record.sh [output folder, default tests/fixtures/web-p6] [base url, default http://127.0.0.1:8480]
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=scripts/lib/ui.sh
. "$here/../lib/ui.sh"
out=${1:-$here/../../tests/fixtures/web-p6}
base=${2:-http://127.0.0.1:8480}
step "Record the answers of $base into $out"
token=$(ask_secret "API token (hn_...):")
[ -n "$token" ] || fail "No token given."
mkdir -p "$out" || fail "Cannot create $out."
note "Recording, about a minute (spin would close stdin, which carries the token)."
if python3 -I "$here/web-p6-record.py" "$out" "$base" 40 <<<"$token" >/dev/null; then
  ok "Recorded. Look through $out before you commit it."
else
  fail "The recording failed."
fi

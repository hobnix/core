#!/usr/bin/env bash
# Dev tool (not an `hs` command), #1430 step 0: record what the sign-in routes of this server answer today, for the port to hobnix-web and
# hobnixd. Run it as root on a real server. It only reads: GET /api/session, /api/sessions and /api/events with a throwaway API token it
# creates here (viewer, one day) and revokes at the end, the refusals of a wrong token and of no token, and ONE sign-in with a wrong password
# (a failure of this address: four more within ten minutes would lock it for 30 s). The token goes to the recorder on stdin, never into an
# argument or the environment; no token, cookie value or password is written. Check the files before you commit them.
#   scripts/dev/web-signin-record.sh [output folder, default tests/fixtures/web-signin/recorded] [base url, default http://127.0.0.1:8480]
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=scripts/lib/ui.sh
. "$here/../lib/ui.sh"
out=${1:-$here/../../tests/fixtures/web-signin/recorded}
base=${2:-http://127.0.0.1:8480}
name=signin-record-$$
step "Record the sign-in answers of $base into $out"
mkdir -p "$out" || fail "Cannot create $out."
token=$(HS_PLAIN=1 bash "$here/../token.sh" create "$name" --role viewer --days 1 2>/dev/null | awk -F'\t' '$1 == "token" { print $2 }')
[ -n "$token" ] || fail "Could not create the throwaway token $name (run as root)."
note "Recording, about half a minute (spin would close stdin, which carries the token)."
recorded=false
python3 -I "$here/web-signin-record.py" "$out" "$base" <<<"$token" >/dev/null && recorded=true
token=
if bash "$here/../token.sh" revoke "$name" --yes >/dev/null 2>&1; then
  ok "The throwaway token $name is revoked."
else
  warn "Revoke the throwaway token yourself: hs token revoke $name"
fi
$recorded || fail "The recording failed."
ok "Recorded. Look through $out before you commit it."

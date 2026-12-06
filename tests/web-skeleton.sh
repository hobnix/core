#!/usr/bin/env bash
# #1429 step 0: characterization of the skeleton group (static files, /theme.css, /favicon.svg, /api/hello, the Host refusal), the routes
# hobnix-web serves first. tests/web-skeleton-test.py runs the target of HS_WEB_TARGET on a free port:
# python always, rust (`hobnixd web`, #1429 step 6) when HS_WEB_HOBNIXD names the binary or cargo has built rust/target/debug/hobnixd.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! have python3; then skip "python3 missing"; finish; exit 0; fi

echo "-- skeleton group answers"
if out=$(HS_WEB_TARGET=python python3 -I "$ROOT/tests/web-skeleton-test.py" 2>&1); then pass "skeleton tests ($(grep -E '^Ran ' <<<"$out"))"; else fail "skeleton tests: $(tail -n 25 <<<"$out")"; fi

echo "-- the skeleton group of hobnixd web, with the daemon and without it"
hobnixd=${HS_WEB_HOBNIXD:-$ROOT/rust/target/debug/hobnixd}
if [ -n "${HS_WEB_HOBNIXD:-}" ] && [ ! -x "$hobnixd" ]; then
  fail "HS_WEB_HOBNIXD=$hobnixd is not a program"
elif [ "$(uname -s)" != Linux ] || [ ! -x "$hobnixd" ]; then
  echo "  note  the Rust target is not run here: no hobnixd binary (HS_WEB_HOBNIXD, or cargo build in rust/); the CI job rust runs it"
elif out=$(HS_WEB_TARGET=rust HS_WEB_HOBNIXD="$hobnixd" timeout 200 python3 -I "$ROOT/tests/web-skeleton-test.py" 2>&1); then
  pass "skeleton tests of hobnixd web ($(grep -E '^Ran ' <<<"$out"))"
else
  fail "skeleton tests of hobnixd web: $(tail -n 25 <<<"$out")"
fi

echo "-- the check of the recordings (scripts/dev/web-p6-record.sh skeleton)"
mkdir -p "$WORK/p6/skeleton"
printf '%s\n' '{"method": "HEAD", "path": "/", "foreign_host": true, "https": false, "status": 200, "length": 3, "headers": {"Cache-Control": ["no-cache"], "Strict-Transport-Security": ["max-age=31536000"]}, "hello": {"locked": false}}' > "$WORK/p6/skeleton/a.json"
o=$(python3 -I "$ROOT/tests/web-p6-fixtures.py" skeleton "$WORK/p6" 2>&1); rc=$?
check_eq "a bad recording fails" 1 "$rc"
check_match "the security headers are named" "nosniff or no-referrer" "$o"
check_match "the CSP is named" "frame-ancestors" "$o"
check_match "no-store comes first" "does not start with no-store" "$o"
check_match "HSTS only over HTTPS" "Strict-Transport-Security" "$o"
check_match "HEAD has no body" "HEAD with a body" "$o"
check_match "a foreign Host is 421" "not 421" "$o"
check_match "the hello meta keys" "hs-hello keys" "$o"
csp="default-src 'self'; frame-ancestors 'none'"
printf '{"method": "GET", "path": "/", "foreign_host": false, "https": false, "status": 200, "length": 3, "headers": {"Cache-Control": ["no-store", "no-cache"], "X-Content-Type-Options": ["nosniff"], "Referrer-Policy": ["no-referrer"], "Content-Security-Policy": ["%s"]}, "hello": {"domain": null, "local_user": "a", "locked": false, "setup": {"open": false}}}\n' "$csp" > "$WORK/p6/skeleton/a.json"
check_eq "a good recording passes" "ok 1" "$(python3 -I "$ROOT/tests/web-p6-fixtures.py" skeleton "$WORK/p6" 2>&1)"
finish

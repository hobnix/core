#!/usr/bin/env bash
# #1431, #1432: events, live posts, streams and the browser terminal of web-serve.py and of `hobnixd web`, side by side
# (tests/web-side-by-side-test.py). It needs two programs cargo builds: rust/target/debug/hobnixd and the test-only daemon
# rust/target/debug/examples/web_test_daemon (or HS_WEB_HOBNIXD and HS_WEB_TEST_DAEMON). The CI job rust runs it.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! have python3; then skip "python3 missing"; finish; exit 0; fi
hobnixd=${HS_WEB_HOBNIXD:-$ROOT/rust/target/debug/hobnixd}
daemon=${HS_WEB_TEST_DAEMON:-$ROOT/rust/target/debug/examples/web_test_daemon}
if [ "$(uname -s)" != Linux ]; then skip "needs Linux"; finish; exit 0; fi
if [ -z "${HS_WEB_HOBNIXD:-}${HS_WEB_TEST_DAEMON:-}" ] && { [ ! -x "$hobnixd" ] || [ ! -x "$daemon" ]; }; then
  skip "no Rust binaries (cargo build -p hobnix-daemon --bin hobnixd --example web_test_daemon in rust/)"; finish; exit 0
fi

echo "-- web-serve.py and hobnixd web answer the same"
if out=$(HS_WEB_HOBNIXD="$hobnixd" HS_WEB_TEST_DAEMON="$daemon" timeout 400 python3 -I -W ignore "$ROOT/tests/web-side-by-side-test.py" 2>&1); then
  pass "side by side ($(grep -E '^Ran ' <<<"$out"))"
else
  fail "side by side: $(tail -n 30 <<<"$out")"
fi
finish

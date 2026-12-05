#!/usr/bin/env bash
# #1429 step 3: scripts/web-serve.py on the legacy socket behind hobnix-web (HS_WEB_LEGACY_SOCKET): socket mode and group, and the client
# address and scheme taken only from the forwarder's headers (ADR 0037 rule 3). tests/web-legacy-socket-test.py talks HTTP over a temp socket.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! have python3; then skip "python3 missing"; finish; exit 0; fi

echo "-- web backend on the legacy socket"
if out=$(python3 -I "$ROOT/tests/web-legacy-socket-test.py" 2>&1); then pass "legacy socket tests ($(grep -E '^Ran ' <<<"$out"))"; else fail "legacy socket tests: $(tail -n 25 <<<"$out")"; fi
finish

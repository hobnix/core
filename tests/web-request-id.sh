#!/usr/bin/env bash
# Request ids of a web Start (ADR 0038 JR5, scripts/web-serve.py RequestIds): a resend within 24 h runs nothing and gets the first answer, the
# key with another change is job.request-id-reused (header Idempotency-Key, ADR 0039 rule 13), the command gets HS_REQUEST_ID. Fake helpers.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! have python3; then skip "python3 missing"; finish; exit 0; fi

echo "-- web request ids"
if out=$(python3 -I "$ROOT/tests/web-request-id-test.py" 2>&1); then pass "web request id tests ($(grep -E '^Ran ' <<<"$out"))"; else fail "web request id tests: $(tail -n 25 <<<"$out")"; fi
finish

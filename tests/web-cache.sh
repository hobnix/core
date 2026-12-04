#!/usr/bin/env bash
# The read cache of the web interface (scripts/web-serve.py Reads, Warmer): survives a restart, keeps every read without arguments and everything
# that was asked for warm, shows an old answer at once while a new one is read. `hs` is not called (the runner is replaced).
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! have python3; then skip "python3 missing"; finish; exit 0; fi
echo "-- read cache"
if out=$(python3 -I "$ROOT/tests/web-cache-test.py" 2>&1); then pass "read cache tests ($(grep -E '^Ran ' <<<"$out"))"; else fail "read cache: $(tail -n 25 <<<"$out")"; fi

echo "-- the pages' first reads are allowlisted reads (prefetch)"
if have node; then
  if o=$(node "$ROOT/tests/web-prefetch.mjs" 2>&1); then pass "prefetch paths ($(grep -E '^  -> ' <<<"$o"))"; else fail "prefetch: $(tail -n 12 <<<"$o")"; fi
else skip "node missing"; fi
# #1431 step 0: the answers a real server gave (tests/fixtures/web-p6, recorded by scripts/dev/web-p6-record.sh) keep their shape
if have python3; then
  o=$(python3 -I "$ROOT/tests/web-p6-fixtures.py" reads 2>&1)
  case $o in none) skip "no recorded answers yet (reads)" ;; ok*) pass "recorded answers keep their shape (reads: $o)" ;; *) fail "recorded answers: $(head -n 8 <<<"$o")" ;; esac
fi
# the check itself: a refusal without a reason, a wrong header pair and a token in a recording are found
mkdir -p "$WORK/p6/reads"
printf '%s\n' '{"status": 403, "headers": {"Content-Type": "application/json", "X-HS-Status": "fresh"}, "body": {}}' > "$WORK/p6/reads/a.json"
o=$(python3 -I "$ROOT/tests/web-p6-fixtures.py" reads "$WORK/p6" 2>&1); rc=$?
check_eq "a bad recording fails" 1 "$rc"
check_match "the header pair is named" "come together" "$o"
check_match "a refusal needs a reason" "without error" "$o"
printf '%s\n' '{"status": 200, "headers": {"Content-Type": "application/json"}, "body": {"t": "hn_abc"}}' > "$WORK/p6/reads/a.json"
check_match "a token in a recording is found" "holds a token" "$(python3 -I "$ROOT/tests/web-p6-fixtures.py" reads "$WORK/p6" 2>&1)"
finish

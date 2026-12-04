#!/usr/bin/env bash
# Demand-driven sampling (docs/PLAN-live-interface.md step 15, D14): the table `demand`, column 9 of live-topics.tsv, the collector's pace, the leases of hs-web.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! have python3; then skip "python3 missing"; finish; exit 0; fi
echo "-- live demand (leases, idle interval)"
if out=$(python3 -I "$ROOT/tests/live-demand-test.py" 2>&1); then pass "live demand tests ($(grep -E '^Ran ' <<<"$out"))"; else fail "live demand: $(tail -n 25 <<<"$out")"; fi
# #1431 step 0: the answers a real server gave (tests/fixtures/web-p6, recorded by scripts/dev/web-p6-record.sh) keep their shape
if have python3; then
  o=$(python3 -I "$ROOT/tests/web-p6-fixtures.py" live 2>&1)
  case $o in none) skip "no recorded answers yet (live)" ;; ok*) pass "recorded answers keep their shape (live: $o)" ;; *) fail "recorded answers: $(head -n 8 <<<"$o")" ;; esac
fi
finish

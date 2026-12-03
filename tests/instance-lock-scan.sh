#!/usr/bin/env bash
# The rule of ADR 0038 JR28 and JR29 (#1339): every change to an instance in the code that runs on a server goes through `ict` under its
# lock. scripts/dev/instance_lock_scan.py reads that code; this test fails on any finding it reports. What counts as a finding is the
# scanner's definition (its self-test: tests/instance-lock-scan-self.sh). No root, no Incus.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! command -v python3 >/dev/null 2>&1; then skip "python3 is not installed: instance-lock-scan not run"; finish; exit $?; fi

echo "-- the code that runs on a server changes no instance outside the lock"
# a crash must not look like "no finding": the scanner always ends with its count line
if out=$(PYTHONDONTWRITEBYTECODE=1 python3 "$SCRIPTS/dev/instance_lock_scan.py" 2>&1); then rc=0; else rc=$?; fi
out=$(tr -d '\r' <<<"$out")
summary=$(tail -n 1 <<<"$out")
check_eq "the scanner ran to its end" "0" "$rc"
check "the scanner gave its count" grep -Eq '^[0-9]+ file\(s\) read' <<<"$summary"
check_eq "no change of an instance outside the lock (fix each place: ict under ilock, or rewrite what the scanner cannot read)" \
  "" "$(sed '$d' <<<"$out")"

finish

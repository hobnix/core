#!/usr/bin/env bash
# scripts/lib/job.sh hs_job when the job list cannot be saved (ADR 0038 JR20): a normal change starts nothing and says why; a repair
# action (HS_JOB_REPAIR=1 on its hs_job call) starts without a record and writes a line to the system log. Stand-ins of systemd-run
# and logger record their calls. No root, no systemd.
set -uo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir -p "$T/bin"
cat > "$T/bin/systemd-run" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$HS_FAKE_LOG"
FAKE
cat > "$T/bin/logger" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$HS_FAKE_LOGGER"
FAKE
chmod +x "$T/bin/systemd-run" "$T/bin/logger"
: > "$T/file"   # a path under a regular file: no record can be made there, not even by root
export PATH="$T/bin:$PATH" HS_FAKE_LOG="$T/calls" HS_FAKE_LOGGER="$T/logged" HS_STATE_DIR="$T/state" HS_JOB_NOBUMP=1 HS_PLAIN=1
fail=0
check() { if [ "$2" = "$3" ]; then echo "ok:   $1"; else echo "FAIL: $1 (got: $3 | want: $2)"; fail=1; fi; }
count() { if [ -f "$1" ]; then grep -c -- "$2" "$1" || true; else echo 0; fi; }
run() { HS_JOBS_DIR=$1 bash -c ". '$here/scripts/lib/job.sh'; $2"; }

# 1. a normal change: refused before systemd-run, the reason on stderr
rc=0; err=$(run "$T/file/jobs" 'hs_job pool-sync "hs pool bulk sync" -- true' 2>&1 >/dev/null) || rc=$?
check "a normal change without a record returns 1" "1" "$rc"
check "no unit is asked for" "0" "$(count "$T/calls" '^--quiet')"
check "stderr says the job list cannot be saved" "1" "$(grep -c 'cannot be saved' <<<"$err")"

# 2. a repair action: started without HS_JOB_ID, one line in the system log
rc=0; run "$T/file/jobs" 'HS_JOB_REPAIR=1 hs_job system-gc "hs system gc 14" -- true' >/dev/null 2>&1 || rc=$?
check "a repair action starts" "0" "$rc"
check "its unit is asked for" "1" "$(count "$T/calls" '^--quiet')"
check "it gets no HS_JOB_ID" "0" "$(count "$T/calls" HS_JOB_ID=)"
check "it does not pass the repair mark into the unit" "0" "$(count "$T/calls" HS_JOB_REPAIR)"
check "the system log gets one line naming the action" "1" "$(count "$T/logged" 'repair action hs system gc 14 runs without a job record')"

# 3. a writable job list: as before, the record is made and named
: > "$T/calls"
rc=0; run "$T/jobs" 'hs_job pool-sync "hs pool bulk sync" -- true' >/dev/null 2>&1 || rc=$?
check "with a writable job list the change starts" "0" "$rc"
check "the unit gets its record" "1" "$(count "$T/calls" HS_JOB_ID=)"
check "a record was made" "1" "$(find "$T/jobs" -name '*.json' 2>/dev/null | wc -l | tr -d ' ')"

# 4. the repair callers set the mark, no other script does
for f in disk-recover.sh apps-recover.sh system-change.sh lib/hs.sh; do
  check "$f marks its repair start" "1" "$(grep -c 'HS_JOB_REPAIR=' "$here/scripts/$f")"
done
others=$(grep -rl 'HS_JOB_REPAIR=' "$here/scripts" | sed "s|^$here/scripts/||" | grep -vxE 'disk-recover.sh|apps-recover.sh|system-change.sh|lib/hs.sh|lib/job.sh' || true)
check "no other script marks a repair action" "" "$others"
check "system-change.sh marks update, rebuild, rollback and gc only" "1" "$(grep -c 'update|rebuild|rollback|gc) repair=1' "$here/scripts/system-change.sh")"
check "hs.sh marks the update, rebuild, system gc and disk recover rows only" "1" "$(grep -c 'update|rebuild|"system gc"|"disk <disk> recover") repair=1' "$here/scripts/lib/hs.sh")"

# 5. from a terminal (hs.sh long_guard, answered yes): hs system gc and hs disk <disk> recover start without a record, a normal
# long command does not
for cmd in "system gc" "disk sdb recover" "pool bulk sync"; do
  : > "$T/calls"; : > "$T/logged"
  read -ra words <<<"$cmd"
  out=$(printf 'y\n' | env -u HS_CALLER HS_FORCE_TTY=1 HS_JOBS_DIR="$T/file/jobs" bash "$here/scripts/lib/hs.sh" "${words[@]}" 2>&1)
  if [ "$cmd" = "pool bulk sync" ]; then
    check "hs $cmd from a terminal is refused" "0" "$(count "$T/calls" '^--quiet')"
    check "hs $cmd says why" "1" "$(grep -c 'cannot be saved' <<<"$out")"
  else
    check "hs $cmd from a terminal starts" "1" "$(count "$T/calls" '^--quiet')"
    check "hs $cmd writes its line to the system log" "1" "$(count "$T/logged" 'repair action')"
  fi
done

exit $fail

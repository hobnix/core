#!/usr/bin/env bash
# tests/vault-change.sh, unchanged, against the Rust implementation of hs sys secrets plan|start (rust:secrets, docs/adr/0001-rust-strangler.md),
# then the shell script and the binary side by side: stdout, stderr, exit code and the started jobs must be the same for every input.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, or off Linux, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_LOG HS_CALLER HS_GUIDED_TTY
shim() {   # shim <file>: what hs does for a rust:secrets row (HS_SCRIPTS = the folder of the file)
  printf '#!/usr/bin/env bash\nHS_SCRIPTS=$(cd "$(dirname "$0")" && pwd) exec "%s" secrets "$@"\n' "$bin" > "$1"
}

echo "-- tests/vault-change.sh against the binary"
tree=$WORK/tree; mkdir -p "$tree/tests" "$tree/scripts/lib"
cp "$root/tests/lib.sh" "$root/tests/vault-change.sh" "$tree/tests/"
cp "$root/scripts/lib/"*.sh "$tree/scripts/lib/"
shim "$tree/scripts/vault-change.sh"
if bash "$tree/tests/vault-change.sh" > "$WORK/unchanged.log" 2>&1; then pass "tests/vault-change.sh passes against Rust"
else fail "tests/vault-change.sh against Rust: $(grep FAIL "$WORK/unchanged.log" | head -n 5 | tr '\n' ' ')"; fi

echo "-- shell and Rust give the same answer"
T=$'\t'
cat > "$WORK/vault.sh" <<FAKE
#!/usr/bin/env bash
state=\$(cat "$WORK/vault-state")
case "\$1" in usage) [ "\$state" = none ] || printf 'state${T}%s\n' "\$state" ;; esac
FAKE
cp "$WORK/vault.sh" "$WORK/secrets.sh"
export HS_VAULT=$WORK/vault.sh HS_SECRETS=$WORK/secrets.sh HS_PLAIN=1 HS_LANG=en
for d in sh rs; do
  mkdir -p "$WORK/$d/lib"; : > "$WORK/$d.jobs"
  printf 'hs_job() { echo "JOB $*" >> "%s"; echo hs-job-test-1; }\n' "$WORK/$d.jobs" > "$WORK/$d/lib/job.sh"
done
cp "$SCRIPTS/vault-change.sh" "$WORK/sh/vault-change.sh"
cp "$SCRIPTS/lib/refuse-code.sh" "$SCRIPTS/lib/error-codes.tsv" "$WORK/sh/lib/"
cp "$SCRIPTS/lib/job-start.sh" "$WORK/rs/lib/"   # how the binary reaches hs_job
shim "$WORK/rs/vault-change.sh"
cases=("" "plan" "bogus|header-backup" "plan|init" "plan|bind|a|b" "start|init"
  "plan|header-backup" "plan|header-backup|extra" "plan|move" "plan|move|restic-password" "plan|move|a|b.c_d-e" "plan|move|a b" "plan|move|-x"
  "plan|close" "plan|close|--bogus" "plan|close|--confirm" "plan|close|--confirm|close" "plan|secrets-fix" "plan|secrets-fix|x"
  "start|header-backup" "start|move|restic-password" "start|close" "start|close|--confirm|nope" "start|close|--confirm|close"
  "start|close|--confirm|close|--confirm|nope" "start|secrets-fix")
for st in open closed none; do
  printf '%s\n' "$st" > "$WORK/vault-state"
  for c in "${cases[@]}"; do
    a=(); [ -z "$c" ] || IFS='|' read -ra a <<<"$c"
    for d in sh rs; do
      rc=0; timeout 20 bash "$WORK/$d/vault-change.sh" ${a[@]+"${a[@]}"} </dev/null >"$WORK/$d.out" 2>"$WORK/$d.err" || rc=$?
      echo "$rc" > "$WORK/$d.rc"
    done
    if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.err" "$WORK/rs.err" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then
      pass "same: $st ${c//|/ }"
    else
      fail "differs: $st '${c//|/ }': shell rc $(cat "$WORK/sh.rc") [$(tr '\t\n' '> ' <"$WORK/sh.out")] rust rc $(cat "$WORK/rs.rc") [$(tr '\t\n' '> ' <"$WORK/rs.out")] $(head -c 200 "$WORK/rs.err")"
    fi
  done
done
if cmp -s "$WORK/sh.jobs" "$WORK/rs.jobs"; then pass "the same jobs, with the same words"; else fail "jobs differ: $(diff "$WORK/sh.jobs" "$WORK/rs.jobs" | head -n 6 | tr '\n' ' ')"; fi

echo "-- a job started by the binary, with the real lib/job.sh: who started it, and a path with an umlaut"
# The binary runs its scripts with a cleared environment and LC_ALL=C; the shell side keeps the caller's UTF-8 locale. systemd-run is
# a stand-in that keeps its words; the job record is written for real.
if ! command -v python3 >/dev/null 2>&1; then skip "the job record needs python3"; finish; fi
mkdir -p "$WORK/Tür/bin"
printf 'open\n' > "$WORK/vault-state"
cp "$WORK/vault.sh" "$WORK/Tür/vault.sh"
printf '#!/usr/bin/env bash\nprintf "%%s\\n" "$@" > "%s"\n' "$WORK/Tür/systemd-run.log" > "$WORK/Tür/bin/systemd-run"
chmod +x "$WORK/Tür/bin/systemd-run"
started() {   # started <side> <VARIABLE=value>...: the record and the words for systemd-run of one `start header-backup`
  local side=$1 rc=0; shift
  local jobs=$WORK/Tür/jobs command=(bash "$SCRIPTS/vault-change.sh")   # one folder for both: systemd-run gets its path
  [ "$side" = sh ] || command=("$bin" secrets)
  rm -rf "$jobs" "$WORK/Tür/systemd-run.log"; mkdir -p "$jobs"
  env -u SUDO_USER -u USER -u HS_JOB_INITIATOR PATH="$WORK/Tür/bin:$PATH" LC_ALL=en_US.UTF-8 HS_SCRIPTS="$SCRIPTS" \
    HS_VAULT="$WORK/Tür/vault.sh" HS_CALLER=ui HS_JOBS_DIR="$jobs" HS_JOB_NOBUMP=1 HS_EVENT_NOROOT=1 HS_STATE_DB="$WORK/Tür/state.db" \
    HS_LIVE_LOG="$WORK/Tür/live.log" "$@" timeout 20 "${command[@]}" start header-backup </dev/null >"$WORK/Tür/$side.out" 2>"$WORK/Tür/$side.err" || rc=$?
  echo "$rc" > "$WORK/Tür/$side.rc"
  python3 -c 'import glob, json, sys
for f in glob.glob(sys.argv[1] + "/*.json"):
    r = json.load(open(f, encoding="utf-8"))
    print(r["initiator"], r["source"], r["slug"], r["description"], r["state"], sep="|")' "$jobs" > "$WORK/Tür/$side.record"
  # the time in the unit name and the random end of the job id differ from run to run
  sed -E 's/(hs-job-vault-header-backup)-[0-9]{6}/\1-TIME/g; s/HS_JOB_ID=.*/HS_JOB_ID=ID/' "$WORK/Tür/systemd-run.log" > "$WORK/Tür/$side.run" 2>/dev/null || : > "$WORK/Tür/$side.run"
  sed -E 's/(hs-job-vault-header-backup)-[0-9]{6}/\1-TIME/g' "$WORK/Tür/$side.out" > "$WORK/Tür/$side.answer"
}
for who in "SUDO_USER=jürgen USER=root" "USER=jürgen"; do
  read -ra variables <<<"$who"
  started sh "${variables[@]}"; started rs "${variables[@]}"
  check_eq "the job records its initiator ($who)" "jürgen|web|vault-header-backup|hs vault header-backup|queued" "$(cat "$WORK/Tür/rs.record")"
  for what in record run answer rc; do
    if cmp -s "$WORK/Tür/sh.$what" "$WORK/Tür/rs.$what"; then pass "same $what as the shell ($who)"
    else fail "$what differs ($who): $(diff "$WORK/Tür/sh.$what" "$WORK/Tür/rs.$what" | head -n 6 | tr '\n' ' ') $(head -c 300 "$WORK/Tür/rs.err")"; fi
  done
done
if grep -qxF "$WORK/Tür/vault.sh" "$WORK/Tür/rs.run"; then pass "the path with an umlaut reaches systemd-run as it is"; else fail "path: $(tr '\n' ' ' < "$WORK/Tür/rs.run")"; fi
finish

#!/usr/bin/env bash
# `hs backup verify` (#1443): the check runs in `hobnix backup-verify run`; the old `restic check` call is the way back ONLY while Rust did not run.
# The fallback rule: no hobnix, or exit 3/126/127, runs the old call; any other end of a run that started is final (the old check never runs
# after it). Cases with a fake hobnix always run; the cases with the real binary run when HOBNIX_REAL_BIN names one (the `rust` job of CI does).
# restic is a stand-in that logs its calls. No root, no disk, no real restic.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en TZ=UTC LC_ALL=C HS_STATE_DIR=$WORK/state HS_BULK=$WORK/bulk HS_BACKUP_NO_MOUNT=1 HS_BACKUP_NEW_SHARES=on
export HS_BACKUP_MOUNT=$WORK/mnt HS_BACKUP_REPO=$WORK/repo HS_VAULT_DIR=$WORK/vault HS_AUDIT_OFF=1 HS_LIVE_LOG=$WORK/live.log HS_BACKUP_HOST_FILES=$WORK/state
export LOG=$WORK/calls.log MARK=$WORK/marks

REAL_BIN=${HOBNIX_REAL_BIN:-}
[ -z "$REAL_BIN" ] || [ -x "$REAL_BIN" ] || { fail "HOBNIX_REAL_BIN is not executable: $REAL_BIN"; REAL_BIN=; }

BIN=$WORK/bin; mkdir -p "$BIN"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/systemctl"
# the real binary clears the environment: the log and the exit code are in files, not variables
cat > "$BIN/restic" <<FAKE
#!/usr/bin/env bash
echo "restic \$*" >> "$LOG"
case " \$* " in *" check "*) echo "restic says: checking"; [ ! -s "$WORK/restic-rc" ] || exit "\$(cat "$WORK/restic-rc")" ;; esac
exit 0
FAKE
# a hobnix that runs the check as the case says: it leaves a mark, then exits with FAKE_RUN_RC
cat > "$BIN/hobnix" <<'FAKE'
#!/usr/bin/env bash
case "$1 $2" in
  "backup-verify run") echo "run" >> "$MARK"; echo "rust says: checking" >&2; exit "${FAKE_RUN_RC:-0}" ;;
  *) exit 0 ;;
esac
FAKE
chmod +x "$BIN"/*
export PATH=$BIN:$PATH

fresh() {
  rm -rf "${WORK:?}/restic-rc" "${WORK:?}/state" "${WORK:?}/repo" "${WORK:?}/mnt" "$MARK" "$LOG"
  mkdir -p "$WORK/state" "$WORK/repo/data" "$WORK/mnt"
  : > "$WORK/repo/config"; echo secret > "$WORK/state/restic-password"
  : > "$MARK"; : > "$LOG"
}
RC=0; OUT=""
verify() { RC=0; OUT=$(bash "$SCRIPTS/backup.sh" verify 2>&1 </dev/null) || RC=$?; }
has() { grep -q "$1" <<<"$OUT"; }
CHECK="restic -r $WORK/repo --password-file $WORK/state/restic-password check --read-data-subset=10%"
ran() { grep -c -- "$CHECK" "$LOG" || true; }

# no hobnix at all: the old call, argv exact
fresh; mkdir -p "$WORK/solo"; ln -sf "$BIN/restic" "$BIN/systemctl" "$WORK/solo/"
HOBNIX_BIN="" PATH=$WORK/solo:/usr/bin:/bin verify
if [ "$RC" -eq 0 ] && [ "$(ran)" = 1 ] && [ ! -s "$MARK" ] && has 'Opening the backup repository' && has 'Reading a tenth of the stored data' && has 'restic says: checking'; then pass "no hobnix: the old call, argv exact, steps as before"
else fail "no hobnix (rc $RC)"; echo "$OUT" | head -n 8; cat "$LOG"; fi

# no hobnix, restic fails: its exit status is passed on
fresh; echo 3 > "$WORK/restic-rc"
HOBNIX_BIN="" PATH=$WORK/solo:/usr/bin:/bin verify
if [ "$RC" -eq 3 ] && [ "$(ran)" = 1 ]; then pass "no hobnix: a failing check ends with restic's status"
else fail "no hobnix, failing (rc $RC)"; fi

# Rust done: the old call does not run
fresh
HOBNIX_BIN=$BIN/hobnix verify
if [ "$RC" -eq 0 ] && [ "$(cat "$MARK")" = run ] && [ "$(ran)" = 0 ] && [ ! -s "$LOG" ] && has 'Reading a tenth of the stored data' && has 'rust says: checking'; then pass "run done: the old call stays out, the steps are as before"
else fail "run done (rc $RC)"; echo "$OUT" | head -n 8; fi

# not run (exit 3, 126, 127): the old call runs, once
for code in 3 126 127; do
  fresh
  FAKE_RUN_RC=$code HOBNIX_BIN=$BIN/hobnix verify
  if [ "$RC" -eq 0 ] && [ "$(ran)" = 1 ] && [ "$(grep -c run "$MARK")" = 1 ]; then pass "run exits $code: the old call runs after it"
  else fail "run exits $code (rc $RC)"; fi
done

# THE RULE: a run that started and failed (1, 2, 101, anything but 3, 126, 127) is final: no second check
for code in 1 2 101; do
  fresh
  FAKE_RUN_RC=$code HOBNIX_BIN=$BIN/hobnix verify
  if [ "$RC" -eq "$code" ] && [ "$(grep -c run "$MARK")" = 1 ] && [ ! -s "$LOG" ]; then pass "run exits $code: final, the old check did not run (no restic call, status passed on)"
  else fail "run exits $code (rc $RC)"; echo "$OUT" | head -n 8; cat "$LOG"; fi
done

# the options of the call: the local repository and its password file, nothing else
cat > "$BIN/hobnix-args" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" > "$MARK"
FAKE
chmod +x "$BIN/hobnix-args"
fresh
HOBNIX_BIN=$BIN/hobnix-args verify
if [ "$RC" -eq 0 ] && [ "$(cat "$MARK")" = "backup-verify run --repo $WORK/repo --password-file $WORK/state/restic-password" ]; then pass "the arguments of the run"
else fail "arguments (rc $RC): $(cat "$MARK")"; fi

if [ -n "$REAL_BIN" ]; then   # without the binary only the cases above run (a shard has none, and a skip fails there)
  fresh
  HOBNIX_BIN=$REAL_BIN verify
  if [ "$RC" -eq 0 ] && [ "$(ran)" = 1 ] && [ "$(wc -l < "$LOG")" = 1 ] && has 'restic says: checking' && has 'Reading a tenth of the stored data'; then
    pass "real binary (rust): restic gets the argv, its text reaches the terminal, no second check"
  else fail "real binary (rust) (rc $RC)"; echo "$OUT" | head -n 8; cat "$LOG"; fi
  fresh; echo 3 > "$WORK/restic-rc"
  HOBNIX_BIN=$REAL_BIN verify
  if [ "$RC" -ne 0 ] && [ "$(ran)" = 1 ] && has 'restic says: checking'; then pass "real binary (rust): a failing restic is final, restic ran once"
  else fail "real binary, restic fails (rc $RC)"; echo "$OUT" | head -n 8; fi
  # no repository: refused before restic (exit 3), the old call runs and reports what restic says
  fresh; rm "$WORK/repo/config"
  HOBNIX_BIN=$REAL_BIN verify
  if [ "$RC" -ne 0 ] && has 'No backup repository'; then pass "real binary (rust): no repository is reported by Bash before any run"
  else fail "no repository (rc $RC)"; fi
fi
finish

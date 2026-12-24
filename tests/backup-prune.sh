#!/usr/bin/env bash
# `hs backup prune` (#1443): the changes run in `hobnix backup-prune apply`, the old Bash code is the way back ONLY while nothing has changed.
# The fallback rule: a missing hobnix or a failing `plan` runs the old code; `apply` runs once, and after it has started a failure is final
# (the old code never runs after it). Cases with a fake hobnix always run; the cases with the real binary run when HOBNIX_REAL_BIN names one
# (the `rust` job of CI does). restic is a stand-in that logs its calls. No root, no disk, no real restic.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en TZ=UTC LC_ALL=C HS_STATE_DIR=$WORK/state HS_BULK=$WORK/bulk HS_BACKUP_NO_MOUNT=1 HS_BACKUP_NEW_SHARES=on
export HS_BACKUP_MOUNT=$WORK/mnt HS_BACKUP_REPO=$WORK/repo HS_VAULT_DIR=$WORK/vault HS_AUDIT_OFF=1 HS_LIVE_LOG=$WORK/live.log HS_BACKUP_HOST_FILES=$WORK/state
export LOG=$WORK/calls.log MARK=$WORK/marks

REAL_BIN=${HOBNIX_REAL_BIN:-}
[ -z "$REAL_BIN" ] || [ -x "$REAL_BIN" ] || { fail "HOBNIX_REAL_BIN is not executable: $REAL_BIN"; REAL_BIN=; }

BIN=$WORK/bin; mkdir -p "$BIN"
printf '#!/usr/bin/env bash\nprintf "%%s\\n" "     1B-blocks" "500000000000"\n' > "$BIN/df"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/systemctl"
printf '#!/usr/bin/env bash\nexit 1\n' > "$BIN/pgrep"
# the real binary clears the environment: the log and the exit code are in files, not variables
cat > "$BIN/restic" <<FAKE
#!/usr/bin/env bash
echo "restic \$*" >> "$LOG"
case " \$* " in *" forget "*) echo "restic says: forgetting"; [ ! -s "$WORK/restic-rc" ] || exit "\$(cat "$WORK/restic-rc")" ;; esac
exit 0
FAKE
# a hobnix that answers `plan` with a count and runs `apply` as the case says: it leaves a mark, then exits with FAKE_APPLY_RC
cat > "$BIN/hobnix" <<'FAKE'
#!/usr/bin/env bash
case "$1 $2" in
  "backup-prune plan") echo "plan" >> "$MARK"; [ "${FAKE_PLAN_RC:-0}" -eq 0 ] || exit "$FAKE_PLAN_RC"; printf 'tmp_files\t2\n' ;;
  "backup-prune apply") echo "apply" >> "$MARK"; printf 'tmp_deleted\t2\n'; exit "${FAKE_APPLY_RC:-0}" ;;
  *) exit 0 ;;
esac
FAKE
chmod +x "$BIN"/*
export PATH=$BIN:$PATH

fresh() {
  rm -rf "${WORK:?}/restic-rc" "${WORK:?}/state" "${WORK:?}/repo" "${WORK:?}/mnt" "$MARK" "$LOG"
  mkdir -p "$WORK/state" "$WORK/repo/data/0a" "$WORK/mnt"
  : > "$WORK/repo/config"; echo secret > "$WORK/state/restic-password"
  : > "$WORK/repo/data/0a/ab-tmp-1"; : > "$WORK/repo/data/0a/ab-tmp-2"; : > "$WORK/repo/data/0a/keep"
  : > "$MARK"; : > "$LOG"
}
RC=0; OUT=""
# the cases of the changes run as after the typed name (HS_BACKUP_YES); `ask` below runs the prompt itself
prune() { RC=0; OUT=$(HS_BACKUP_YES=1 bash "$SCRIPTS/backup.sh" prune 2>&1 </dev/null) || RC=$?; }
# ask <typed line>: prune without HS_BACKUP_YES, the answer on stdin (no terminal: the prompt reads a line)
ask() { RC=0; OUT=$(printf '%s\n' "$1" | env -u HS_BACKUP_YES bash "$SCRIPTS/backup.sh" prune 2>&1) || RC=$?; }
mkdir -p "$WORK/dev"; : > "$WORK/dev/sdq"; ln -sf "$WORK/dev/sdq" "$WORK/dev/backup"
export HS_BACKUP_DEV=$WORK/dev/backup
forgot() { grep -c ' forget .*--keep-daily 7 --keep-weekly 4 --keep-monthly 6 --prune' "$LOG" || true; }
has() { grep -q "$1" <<<"$OUT"; }

# no hobnix at all: the old code does everything (a PATH without the fake)
fresh; mkdir -p "$WORK/solo"; ln -sf "$BIN/restic" "$BIN/df" "$BIN/systemctl" "$BIN/pgrep" "$WORK/solo/"
HOBNIX_BIN="" PATH=$WORK/solo:/usr/bin:/bin prune
if [ "$RC" -eq 0 ] && [ "$(forgot)" = 1 ] && [ ! -e "$WORK/repo/data/0a/ab-tmp-1" ] && [ -e "$WORK/repo/data/0a/keep" ] && [ ! -s "$MARK" ]; then pass "no hobnix: the old code deletes, forgets and prunes"
else fail "no hobnix (rc $RC)"; echo "$OUT" | head -n 12; fi

# plan fails: old code, apply is never called
fresh
FAKE_PLAN_RC=1 HOBNIX_BIN=$BIN/hobnix prune
if [ "$RC" -eq 0 ] && [ "$(forgot)" = 1 ] && [ ! -e "$WORK/repo/data/0a/ab-tmp-1" ] && [ "$(cat "$MARK")" = plan ]; then pass "plan fails: the old code runs, apply is not called"
else fail "plan fails (rc $RC): $(tr '\n' ' ' < "$MARK")"; fi

# apply done: the old code does not run (its tmp files stay: the fake apply deletes nothing), the messages come from Bash
fresh
HOBNIX_BIN=$BIN/hobnix prune
if [ "$RC" -eq 0 ] && [ "$(cat "$MARK")" = $'plan\napply' ] && [ "$(forgot)" = 0 ] && [ -e "$WORK/repo/data/0a/ab-tmp-1" ] \
  && has '2 leftover temporary file(s) from a run that ran out of space deleted' && has 'Free space on the backup disk' && grep -q '^pruned=' "$WORK/state/backup.state"; then
  pass "apply done: Bash shows the messages and notes the state, the old code stays out"
else fail "apply done (rc $RC)"; echo "$OUT" | head -n 12; fi

# apply refused before any change (exit 3), or not runnable (126, 127): the old code runs, once
for code in 3 126 127; do
  fresh
  FAKE_APPLY_RC=$code HOBNIX_BIN=$BIN/hobnix prune
  if [ "$RC" -eq 0 ] && [ "$(forgot)" = 1 ] && [ ! -e "$WORK/repo/data/0a/ab-tmp-1" ] && [ "$(grep -c apply "$MARK")" = 1 ]; then pass "apply exits $code: the old code runs after it"
  else fail "apply exits $code (rc $RC)"; fi
done

# THE RULE: apply failed after it started (exit 1, or anything but 3, 126, 127): final, the old code never runs
for code in 1 2 101; do
  fresh
  FAKE_APPLY_RC=$code HOBNIX_BIN=$BIN/hobnix prune
  if [ "$RC" -ne 0 ] && has 'Pruning failed' && [ "$(grep -c apply "$MARK")" = 1 ] && [ "$(forgot)" = 0 ] && ! grep -q restic "$LOG" \
    && [ -e "$WORK/repo/data/0a/ab-tmp-1" ] && ! grep -q '^pruned=' "$WORK/state/backup.state" 2>/dev/null; then
    pass "apply exits $code: a final failure, the old code did not run (no restic call, files kept, state not noted)"
  else fail "apply exits $code (rc $RC)"; echo "$OUT" | head -n 8; cat "$LOG"; fi
done

# --dry-run changes nothing and never calls apply; the count comes from plan
fresh
HOBNIX_BIN=$BIN/hobnix bash "$SCRIPTS/backup.sh" prune --dry-run > "$WORK/dry.out" 2>&1 </dev/null || true
if [ "$(cat "$MARK")" = plan ] && grep -q '2 leftover temporary file(s) from a run that ran out of space would be deleted' "$WORK/dry.out" && [ -e "$WORK/repo/data/0a/ab-tmp-1" ]; then pass "dry run: plan only, nothing changed"
else fail "dry run"; fi

# the typed name of the backup disk (ADR 0036): asked before anything changes, the same for the old code and for the binary. The word is the kernel name (sdq).
asked_cases() {   # asked_cases <label> <HOBNIX_BIN value>
  local label=$1 bin=$2
  fresh; HOBNIX_BIN=$bin ask wrong
  if [ "$RC" -ne 0 ] && has 'cancelled' && has 'would be deleted' && has 'This deletes backup snapshots' && ! grep -q -e '--prune' "$LOG" \
    && [ -e "$WORK/repo/data/0a/ab-tmp-1" ] && ! grep -q apply "$MARK" && ! grep -q '^pruned=' "$WORK/state/backup.state" 2>/dev/null && grep -q 'forget --dry-run' "$LOG"; then
    pass "$label: a wrong name cancels, nothing is deleted, no forget --prune"
  else fail "$label: wrong name (rc $RC)"; echo "$OUT" | head -n 12; fi
  fresh; RC=0; OUT=$(env -u HS_BACKUP_YES HOBNIX_BIN=$bin bash "$SCRIPTS/backup.sh" prune 2>&1 </dev/null) || RC=$?
  if [ "$RC" -ne 0 ] && has 'cancelled' && [ -e "$WORK/repo/data/0a/ab-tmp-1" ] && ! grep -q -e '--prune' "$LOG"; then pass "$label: no terminal and no HS_BACKUP_YES is refused"
  else fail "$label: no terminal (rc $RC)"; fi
  fresh; HOBNIX_BIN=$bin ask sdq
  if [ "$RC" -eq 0 ] && { [ "$(forgot)" = 1 ] || grep -q apply "$MARK"; } && has 'This deletes backup snapshots' && has 'Free space on the backup disk'; then pass "$label: the right name runs the prune"
  else fail "$label: right name (rc $RC)"; echo "$OUT" | head -n 12; fi
  fresh; HOBNIX_BIN=$bin prune
  if [ "$RC" -eq 0 ] && { [ "$(forgot)" = 1 ] || grep -q apply "$MARK"; } && ! has 'This deletes backup snapshots'; then pass "$label: HS_BACKUP_YES skips the plan and the prompt"
  else fail "$label: HS_BACKUP_YES (rc $RC)"; fi
}
mkdir -p "$WORK/solo"; ln -sf "$BIN/restic" "$BIN/df" "$BIN/systemctl" "$BIN/pgrep" "$WORK/solo/"
PATH_FULL=$PATH; PATH=$WORK/solo:/usr/bin:/bin
asked_cases "no hobnix" ""
PATH=$PATH_FULL
asked_cases "fake hobnix" "$BIN/hobnix"
# --dry-run asks nothing and prints no plan prompt
fresh; RC=0; OUT=$(env -u HS_BACKUP_YES HOBNIX_BIN=$BIN/hobnix bash "$SCRIPTS/backup.sh" prune --dry-run 2>&1 </dev/null) || RC=$?
if [ "$RC" -eq 0 ] && ! has 'Type the' && ! has 'This deletes backup snapshots' && has 'dry run, nothing changed'; then pass "dry run: no prompt"
else fail "dry run without HS_BACKUP_YES (rc $RC)"; fi

if [ -n "$REAL_BIN" ]; then   # without the binary only the cases above run (a shard has none, and a skip fails there)
  # the real binary: leftovers go (only regular files named *-tmp-* under data/), links and everything else stay, restic gets the argv
  fresh
  mkdir -p "$WORK/outside" "$WORK/repo/data/dir-tmp-1"
  : > "$WORK/outside/target-tmp-1"; : > "$WORK/repo/data/dir-tmp-1/keep"
  ln -s "$WORK/outside/target-tmp-1" "$WORK/repo/data/0a/link-tmp-1"; ln -s "$WORK/outside" "$WORK/repo/data/linkdir"
  HOBNIX_BIN=$REAL_BIN prune
  if [ "$RC" -eq 0 ] && [ ! -e "$WORK/repo/data/0a/ab-tmp-1" ] && [ ! -e "$WORK/repo/data/0a/ab-tmp-2" ] && [ -e "$WORK/repo/data/0a/keep" ] \
    && [ -L "$WORK/repo/data/0a/link-tmp-1" ] && [ -e "$WORK/outside/target-tmp-1" ] && [ -d "$WORK/repo/data/dir-tmp-1" ] && [ -e "$WORK/repo/data/dir-tmp-1/keep" ] \
    && grep -q -- "-r $WORK/repo --password-file $WORK/state/restic-password forget --group-by tags --keep-daily 7 --keep-weekly 4 --keep-monthly 6 --prune" "$LOG" \
    && has '2 leftover temporary file(s) from a run that ran out of space deleted' && has 'restic says: forgetting' && has 'Retention: 7 daily'; then
    pass "real binary (rust): deletes only the leftovers, runs forget --prune, restic's text reaches the terminal"
  else fail "real binary (rust) (rc $RC)"; echo "$OUT" | head -n 12; cat "$LOG"; fi
  asked_cases "real binary (rust)" "$REAL_BIN"
  # a failing restic is final: the leftovers are gone, Bash reports it, restic ran once
  fresh
  echo 1 > "$WORK/restic-rc"
  HOBNIX_BIN=$REAL_BIN prune
  if [ "$RC" -ne 0 ] && has 'Pruning failed' && [ "$(forgot)" = 1 ] && [ ! -e "$WORK/repo/data/0a/ab-tmp-1" ]; then pass "real binary (rust): a failing restic is final, restic ran once"
  else fail "real binary, restic fails (rc $RC)"; echo "$OUT" | head -n 8; fi
fi
finish

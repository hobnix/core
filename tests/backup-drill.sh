#!/usr/bin/env bash
# `hs backup drill [N]` (#1443): the files are picked, restored and compared in `hobnix backup-drill files`; the old Bash code is the way back
# ONLY while Rust did not restore anything. The fallback rule: no hobnix, or exit 1/3/126/127, runs the old code; exit 4 (no file) and exit 5
# (the restore failed) end with the old sentences and the old code never runs after them; any other end is final. Cases with a fake hobnix
# always run; the cases with the real binary run when HOBNIX_REAL_BIN names one (the `rust` job of CI does). restic is a stand-in that
# lists three files, restores what it is asked to and logs its calls. No root, no disk, no real restic.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en TZ=UTC LC_ALL=C HS_STATE_DIR=$WORK/state HS_BULK=$WORK/bulk HS_BACKUP_NO_MOUNT=1 HS_BACKUP_NEW_SHARES=on
export HS_BACKUP_MOUNT=$WORK/mnt HS_BACKUP_REPO=$WORK/repo HS_VAULT_DIR=$WORK/vault HS_AUDIT_OFF=1 HS_LIVE_LOG=$WORK/live.log HS_BACKUP_HOST_FILES=$WORK/state
export LOG=$WORK/calls.log MARK=$WORK/marks LIVE=$WORK/live SNAP=$WORK/snap TMPDIR=$WORK/tmp

REAL_BIN=${HOBNIX_REAL_BIN:-}
[ -z "$REAL_BIN" ] || [ -x "$REAL_BIN" ] || { fail "HOBNIX_REAL_BIN is not executable: $REAL_BIN"; REAL_BIN=; }

BIN=$WORK/bin; mkdir -p "$BIN"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/systemctl"
# restic lists A, B, C (and M when $WORK/with-m exists, which the snapshot does not hold) and restores the includes it has in $SNAP
cat > "$BIN/restic" <<FAKE
#!/usr/bin/env bash
echo "restic \$*" >> "$LOG"
case " \$* " in
  *" ls "*)
    echo '{"struct_type":"snapshot","id":"abc"}'
    echo '{"struct_type":"node","type":"dir","path":"$LIVE","size":0}'
    for f in A B C; do printf '{"struct_type":"node","type":"file","path":"%s","size":4}\n' "$LIVE/\$f"; done
    [ ! -e "$WORK/with-m" ] || printf '{"struct_type":"node","type":"file","path":"%s","size":4}\n' "$LIVE/M" ;;
  *" restore "*)
    [ ! -s "$WORK/restic-rc" ] || exit "\$(cat "$WORK/restic-rc")"
    target=""; includes=()
    while [ \$# -gt 0 ]; do
      case \$1 in --target) target=\$2; shift ;; --include) includes+=("\$2"); shift ;; esac
      shift
    done
    for p in "\${includes[@]}"; do
      [ -f "$SNAP\$p" ] || continue
      mkdir -p "\$target\$(dirname "\$p")"; cp "$SNAP\$p" "\$target\$p"
    done ;;
esac
exit 0
FAKE
# a hobnix that answers `backup-drill files` as the case says: it leaves a mark, prints FAKE_ROWS, then exits with FAKE_RUN_RC
cat > "$BIN/hobnix" <<'FAKE'
#!/usr/bin/env bash
case "$1 $2" in
  "backup-drill files") echo "run" >> "$MARK"; [ -z "${FAKE_ROWS:-}" ] || printf '%b\n' "$FAKE_ROWS"; exit "${FAKE_RUN_RC:-0}" ;;
  *) exit 0 ;;
esac
FAKE
chmod +x "$BIN"/*
export PATH=$BIN:$PATH
T=$'\t'

fresh() {
  rm -rf "${WORK:?}/restic-rc" "${WORK:?}/state" "${WORK:?}/repo" "${WORK:?}/mnt" "${WORK:?}/with-m" "${WORK:?}/tmp" "$LIVE" "$SNAP" "$MARK" "$LOG"
  mkdir -p "$WORK/state" "$WORK/repo/data" "$WORK/mnt" "$WORK/tmp" "$LIVE" "$SNAP$LIVE"
  : > "$WORK/repo/config"; echo secret > "$WORK/state/restic-password"
  for f in A B C; do echo orig > "$SNAP$LIVE/$f"; done
  echo orig > "$LIVE/A"; echo newer > "$LIVE/B"      # A is as backed up, B changed since, C is gone
  : > "$MARK"; : > "$LOG"
}
RC=0; OUT=""
drill() { RC=0; OUT=$(bash "$SCRIPTS/backup.sh" drill "$@" 2>&1 </dev/null) || RC=$?; }
has() { grep -q -- "$1" <<<"$OUT"; }
restores() { grep -c ' restore ' "$LOG" || true; }
state_has() { grep -q "^$1=" "$WORK/state/backup.state" 2>/dev/null; }
ROWS="identical${T}$LIVE/A${T}5\\nchanged${T}$LIVE/B${T}5\\ngone${T}$LIVE/C${T}5"

# no hobnix at all: the old code, one restic restore with all three files, the same sentences
fresh; mkdir -p "$WORK/solo"; ln -sf "$BIN/restic" "$BIN/systemctl" "$WORK/solo/"
HOBNIX_BIN="" PATH=$WORK/solo:/usr/bin:/bin drill
if [ "$RC" -eq 0 ] && [ "$(restores)" = 1 ] && has "$LIVE/A: identical to the original" && has "$LIVE/B: restored, the original has changed since" \
   && has "$LIVE/C: restored (5 bytes), the original is gone" && has '3 of 3 restored' && state_has last_drill && state_has drill_ok && [ -z "$(ls -A "$WORK/tmp")" ]; then
  pass "no hobnix: the old code answers, the state is written, the temporary folder is gone"
else fail "no hobnix (rc $RC)"; echo "$OUT" | head -n 12; cat "$LOG"; fi

# a file that did not come back is bad: the old code says so and writes no drill_ok
fresh; touch "$WORK/with-m"
HOBNIX_BIN="" PATH=$WORK/solo:/usr/bin:/bin drill
if [ "$RC" -ne 0 ] && has "$LIVE/M: not restored" && has '1 file(s) could not be restored' && state_has last_drill && ! state_has drill_ok; then pass "no hobnix: a file that is not restored fails the drill"
else fail "no hobnix, missing file (rc $RC)"; echo "$OUT" | head -n 12; fi

# Rust done: the sentences come from its lines, the old code stays out
fresh
FAKE_ROWS=$ROWS HOBNIX_BIN=$BIN/hobnix drill
if [ "$RC" -eq 0 ] && [ "$(restores)" = 0 ] && [ "$(cat "$MARK")" = run ] && has 'Restoring the files into a temporary folder' && has 'Restore drill: 3 file(s)' \
   && has "$LIVE/A: identical to the original" && has "$LIVE/B: restored, the original has changed since" && has "$LIVE/C: restored (5 bytes), the original is gone" \
   && has '3 of 3 restored' && state_has drill_ok && [ -z "$(ls -A "$WORK/tmp")" ]; then pass "run done: the old code stays out, the sentences and the state are as before"
else fail "run done (rc $RC)"; echo "$OUT" | head -n 12; fi

# a missing row is bad
fresh
FAKE_ROWS="identical${T}$LIVE/A${T}5\\nmissing${T}$LIVE/M${T}-" HOBNIX_BIN=$BIN/hobnix drill
if [ "$RC" -ne 0 ] && has "$LIVE/M: not restored" && has '1 file(s) could not be restored' && state_has last_drill && ! state_has drill_ok; then pass "run done: a missing row fails the drill and writes no drill_ok"
else fail "missing row (rc $RC)"; echo "$OUT" | head -n 12; fi

# not run (exit 3, 126, 127): the old code runs, once
for code in 1 3 126 127; do
  fresh
  FAKE_RUN_RC=$code HOBNIX_BIN=$BIN/hobnix drill
  if [ "$RC" -eq 0 ] && [ "$(restores)" = 1 ] && [ "$(grep -c run "$MARK")" = 1 ] && [ "$(grep -c 'Restoring the files' <<<"$OUT")" = 1 ] && has '3 of 3 restored'; then pass "run exits $code: the old code runs after it, the step is said once"
  else fail "run exits $code (rc $RC)"; echo "$OUT" | head -n 12; fi
done

# a program that ends well and prints nothing is not the answer of hobnix (it always prints a row): the old code runs
fresh
HOBNIX_BIN=$BIN/hobnix drill
if [ "$RC" -eq 0 ] && [ "$(restores)" = 1 ] && has '3 of 3 restored'; then pass "run exits 0 without a row: the old code runs"
else fail "run exits 0 without a row (rc $RC)"; echo "$OUT" | head -n 8; fi

# no file to try (4) and a failed restore (5): the old sentences, the old restore never runs
fresh
FAKE_RUN_RC=4 HOBNIX_BIN=$BIN/hobnix drill
if [ "$RC" -ne 0 ] && has 'No file in the newest shares backup to try' && [ "$(restores)" = 0 ] && ! state_has last_drill; then pass "run exits 4: no file to try, as before"
else fail "run exits 4 (rc $RC)"; echo "$OUT" | head -n 8; fi
fresh
FAKE_RUN_RC=5 HOBNIX_BIN=$BIN/hobnix drill
if [ "$RC" -ne 0 ] && has 'The restore itself failed' && [ "$(restores)" = 0 ] && [ "$(grep -c run "$MARK")" = 1 ] && [ -z "$(ls -A "$WORK/tmp")" ]; then pass "run exits 5: final, the old restore did not run, the folder is gone"
else fail "run exits 5 (rc $RC)"; echo "$OUT" | head -n 8; fi
for code in 2 101; do
  fresh
  FAKE_RUN_RC=$code HOBNIX_BIN=$BIN/hobnix drill
  if [ "$RC" -eq "$code" ] && [ "$(restores)" = 0 ] && [ "$(grep -c run "$MARK")" = 1 ]; then pass "run exits $code: final, status passed on"
  else fail "run exits $code (rc $RC)"; fi
done

# the options of the call
cat > "$BIN/hobnix-args" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" > "$MARK"
exit 4
FAKE
chmod +x "$BIN/hobnix-args"
fresh
HOBNIX_BIN=$BIN/hobnix-args drill 7
if [ "$(sed "s# --target .*# --target TMP#" "$MARK")" = "backup-drill files --repo $WORK/repo --password-file $WORK/state/restic-password --count 7 --target TMP" ] \
   && [[ "$(sed 's#.* --target ##' "$MARK")" == "$WORK"/tmp/* ]]; then pass "the arguments of the run"
else fail "arguments: $(cat "$MARK")"; fi

if [ -n "$REAL_BIN" ]; then   # without the binary only the cases above run (a shard has none, and a skip fails there)
  fresh
  HOBNIX_BIN=$REAL_BIN drill
  if [ "$RC" -eq 0 ] && [ "$(restores)" = 1 ] && [ "$(grep -c ' ls ' "$LOG")" = 1 ] && has "$LIVE/A: identical to the original" && has "$LIVE/B: restored, the original has changed since" \
     && has "$LIVE/C: restored (5 bytes), the original is gone" && has '3 of 3 restored' && state_has drill_ok && [ -z "$(ls -A "$WORK/tmp")" ]; then
    pass "real binary (rust): identical, changed and gone as sentences, one list and one restore, the folder is gone"
  else fail "real binary (rust) (rc $RC)"; echo "$OUT" | head -n 12; cat "$LOG"; fi
  # restic's argv: every picked file is one --include (the order is random), tag shares, newest snapshot
  call=$(grep ' restore ' "$LOG")
  includes=$(grep -o -- '--include [^ ]*' <<<"$call" | sort | tr '\n' ' ')
  if [[ "$call" == "restic -r $WORK/repo --password-file $WORK/state/restic-password restore latest --tag shares --target $WORK/tmp/"* ]] \
     && [ "$includes" = "--include $LIVE/A --include $LIVE/B --include $LIVE/C " ]; then pass "real binary (rust): the argv of restic restore is exact"
  else fail "real binary argv: $call"; fi
  fresh; touch "$WORK/with-m"
  HOBNIX_BIN=$REAL_BIN drill
  if [ "$RC" -ne 0 ] && has "$LIVE/M: not restored" && state_has last_drill && ! state_has drill_ok; then pass "real binary (rust): a file that is not in the restored folder counts as bad"
  else fail "real binary, missing file (rc $RC)"; echo "$OUT" | head -n 12; fi
  fresh; echo 3 > "$WORK/restic-rc"
  HOBNIX_BIN=$REAL_BIN drill
  if [ "$RC" -ne 0 ] && has 'The restore itself failed' && [ "$(restores)" = 1 ]; then pass "real binary (rust): a failing restore is final, restic restored once"
  else fail "real binary, restore fails (rc $RC)"; echo "$OUT" | head -n 8; fi
  # restic's list fails: nothing was restored, the old code runs (and fails the same way)
  fresh; : > "$BIN/restic"; chmod +x "$BIN/restic"
  HOBNIX_BIN=$REAL_BIN drill
  if [ "$RC" -ne 0 ] && has 'No file in the newest shares backup to try'; then pass "real binary (rust): no file, no restore, the old sentence"
  else fail "real binary, empty list (rc $RC)"; echo "$OUT" | head -n 8; fi
fi
finish

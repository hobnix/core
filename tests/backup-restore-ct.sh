#!/usr/bin/env bash
# `hs backup restore ct <ct>` (#1443): the snapshot and the size come from `hobnix backup-restore-ct plan`, the restic call from `apply`; the recipe run, the lock,
# the stop and the start and every sentence stay Bash. The fallback rule: a missing hobnix or a failing `plan` runs the old jq/python3 code; `apply` runs once, exit 3,
# 126 and 127 run the old `R restore` call, any other end is final (the container is still started, the Bash restore never runs). The cases with a real binary run
# when HOBNIX_REAL_BIN names one (the `rust` job of CI does). restic, incus and the recipe are stand-ins that log their calls. No root, no real restic.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en TZ=UTC LC_ALL=C HS_BACKUP_NO_MOUNT=1 HS_AUDIT_OFF=1
unset HS_CALLER HS_BACKUP_YES HS_ILOCK_HELD HS_ILOCK_VIA
ST=$WORK/state
export HS_STATE_DIR=$ST HS_BACKUP_REPO=$WORK/repo HS_BACKUP_MOUNT=$WORK/mnt HS_VAULT_DIR=$WORK/vault HS_LIVE_LOG=$WORK/live.log
export HS_INCUS_ROOT=$WORK/incus HS_ILOCK_DIR=$WORK/lock HS_LOCK=$WORK/bulk.lock HS_LOCK_ADMIN=$WORK/bulk.admin HS_RUN_DIR=$WORK/run
export LOG=$WORK/calls.log MARK=$WORK/marks HS_BACKUP_RESTORE_TARGET=$WORK/live

REAL_BIN=${HOBNIX_REAL_BIN:-}
[ -z "$REAL_BIN" ] || [ -x "$REAL_BIN" ] || { fail "HOBNIX_REAL_BIN is not executable: $REAL_BIN"; REAL_BIN=; }

BIN=$WORK/bin; mkdir -p "$BIN"
# the real binary clears the environment: what the stand-ins do is decided by files, not variables
cat > "$BIN/restic" <<FAKE
#!/usr/bin/env bash
echo "restic \$*" >> "$LOG"
args=("\$@"); target="" inc=""
for ((i = 0; i < \${#args[@]}; i++)); do
  case "\${args[\$i]}" in --target) target=\${args[\$((i + 1))]} ;; --include) inc=\${args[\$((i + 1))]} ;; esac
done
case " \$* " in
  *" snapshots "*) cat "$WORK/snapshots.json" ;;
  *" stats "*) [ ! -e "$WORK/stats-fail" ] || exit 1; echo '{"total_size": 2048}' ;;
  *" restore "*)
    echo "restic says: restoring"
    [ -e "$WORK/restic-nothing" ] || { mkdir -p "\$target\$inc/srv/app"; : > "\$target\$inc/srv/app/conf"; }
    [ ! -s "$WORK/restic-rc" ] || exit "\$(cat "$WORK/restic-rc")" ;;
esac
exit 0
FAKE
printf '#!/usr/bin/env bash\necho "incus $*" >> "%s"\n' "$LOG" > "$BIN/incus"
printf '#!/usr/bin/env bash\necho "recipe $*" >> "%s"\n' "$LOG" > "$BIN/recipe-stub"
# a hobnix that answers `plan` and runs `apply` as the case says: it leaves a mark, then exits with FAKE_APPLY_RC
cat > "$BIN/hobnix" <<'FAKE'
#!/usr/bin/env bash
case "$1 $2" in
  "backup-restore-ct plan") echo "plan" >> "$MARK"; [ "${FAKE_PLAN_RC:-0}" -eq 0 ] || exit "$FAKE_PLAN_RC"; printf '%b\n' "${FAKE_PLAN_OUT:-snapshot\\tcccc0000\\nsize\\t4096}" ;;
  "backup-restore-ct apply") echo "apply $*" >> "$MARK"; printf '%b' "${FAKE_APPLY_OUT:-}"; exit "${FAKE_APPLY_RC:-0}" ;;
  *) exit 0 ;;
esac
FAKE
chmod +x "$BIN"/*
export PATH=$BIN:$PATH HS_INCUS=$BIN/incus HS_BACKUP_RECIPE_CMD=$BIN/recipe-stub

OLD='[{"id":"aaaa0000","time":"2026-01-01T00:00:00Z","tags":["ct:web","partial"]},{"id":"cccc0000","time":"2026-02-01T00:00:00Z","tags":["ct:web","partial"]}]'
fresh() {
  rm -rf "${WORK:?}/restic-rc" "${WORK:?}/restic-nothing" "${WORK:?}/stats-fail" "${WORK:?}/state" "${WORK:?}/repo" "${WORK:?}/live" "$MARK" "$LOG"
  mkdir -p "$WORK/state/backup-rules" "$WORK/repo" "$WORK/live"
  : > "$WORK/repo/config"; echo secret > "$WORK/state/restic-password"
  printf 'include /srv/app\n' > "$WORK/state/backup-rules/web"
  printf '%s' "$OLD" > "$WORK/snapshots.json"
  : > "$MARK"; : > "$LOG"
}
RC=0; OUT=""
restore() { RC=0; OUT=$(bash "$SCRIPTS/backup.sh" restore ct web --yes "$@" 2>&1 </dev/null) || RC=$?; }
has() { grep -q "$1" <<<"$OUT"; }
restic_restores() { grep -c '^restic .* restore ' "$LOG" || true; }
solo=$WORK/solo; mkdir -p "$solo"; ln -sf "$BIN/restic" "$BIN/incus" "$BIN/recipe-stub" "$solo/"   # a PATH without the fake hobnix
PATH_SOLO=$solo:/usr/bin:/bin

# no hobnix at all: the old code does everything (jq, python3, restic)
fresh
HOBNIX_BIN="" PATH=$PATH_SOLO restore
if [ "$RC" -eq 0 ] && [ "$(restic_restores)" = 1 ] && [ ! -s "$MARK" ] && grep -q '^restic .* restore cccc0000 --target .* --include .*/web/rootfs$' "$LOG" && has 'recipe run, backed-up parts put back'; then pass "no hobnix: the old code restores"
else fail "no hobnix (rc $RC)"; echo "$OUT" | head -n 12; fi

# plan unusable (exit 1, another shape): the old code reads the snapshot itself (restic snapshots), the restore itself is still `apply`, once
for how in "FAKE_PLAN_RC=1" "FAKE_PLAN_OUT=whatever" "FAKE_PLAN_OUT=snapshot\\tnot-hex\\nsize\\t1"; do
  fresh
  env "$how" HOBNIX_BIN=$BIN/hobnix bash "$SCRIPTS/backup.sh" restore ct web --yes > "$WORK/out" 2>&1 </dev/null && RC=0 || RC=$?
  if [ "$RC" -eq 0 ] && [ "$(grep -c "^plan" "$MARK")" = 1 ] && [ "$(restic_restores)" = 0 ] && grep -q '^restic .* snapshots --tag ct:web --json' "$LOG" && grep -q '^restic .* stats --mode restore-size' "$LOG" && grep -q -- '--snapshot cccc0000 ' "$MARK"; then pass "plan unusable ($how): the old code finds the snapshot, apply runs once"
  else fail "plan unusable ($how) (rc $RC): $(tr "\n" " " < "$MARK" | cut -c1-40)"; fi
done

# plan says none: the old sentence, nothing runs
fresh
FAKE_PLAN_OUT=none HOBNIX_BIN=$BIN/hobnix restore
if [ "$RC" -ne 0 ] && has 'web has no partial backup (only some parts)' && ! grep -q '^recipe\|^incus \(stop\|start\)' "$LOG"; then pass "plan none: the old sentence, nothing ran"
else fail "plan none (rc $RC)"; echo "$OUT" | head -n 6; fi

# plan answers: the size is in the plan text; apply done: the Bash restore does not run, the recipe and the start do
fresh
HOBNIX_BIN=$BIN/hobnix restore
if [ "$RC" -eq 0 ] && [ "$(cut -d' ' -f1 "$MARK" | tr '\n' ' ')" = 'plan apply ' ] && [ "$(restic_restores)" = 0 ] && has 'newest backup (4.0K)' && grep -q '^recipe web$' "$LOG" && grep -q '^incus stop web' "$LOG" && grep -q '^incus start web' "$LOG" \
   && grep -q -- "--snapshot cccc0000 --target $WORK/live --root $WORK/incus/web/rootfs --path /srv/app" "$MARK"; then
  pass "plan and apply answered: the Bash restore stays out, the recipe, the stop and the start run"
else fail "plan and apply (rc $RC)"; echo "$OUT" | head -n 12; cat "$MARK"; fi

# apply names a missing path: the old warning and the old die text, the container is started
fresh
FAKE_APPLY_OUT='missing\t/srv/app\n' HOBNIX_BIN=$BIN/hobnix restore
if [ "$RC" -ne 0 ] && has '/srv/app: not in the backup' && has 'Not everything came back' && [ "$(restic_restores)" = 0 ] && grep -q '^incus start web' "$LOG"; then pass "apply says a path is missing: the warning, the die text, the start"
else fail "missing path (rc $RC)"; echo "$OUT" | head -n 8; fi

# apply refused before restic started (3), or not runnable (126, 127): the Bash restore runs, once
for code in 3 126 127; do
  fresh
  FAKE_APPLY_RC=$code HOBNIX_BIN=$BIN/hobnix restore
  if [ "$RC" -eq 0 ] && [ "$(restic_restores)" = 1 ] && [ "$(grep -c '^apply' "$MARK")" = 1 ]; then pass "apply exits $code: the Bash restore runs after it, once"
  else fail "apply exits $code (rc $RC)"; echo "$OUT" | head -n 6; fi
done

# THE RULE: apply failed after it started (1, 2, 101, anything else): final, the Bash restore never runs, the container is started
for code in 1 2 101; do
  fresh
  FAKE_APPLY_RC=$code HOBNIX_BIN=$BIN/hobnix restore
  if [ "$RC" -ne 0 ] && [ "$(grep -c '^apply' "$MARK")" = 1 ] && [ "$(restic_restores)" = 0 ] && has 'Not everything came back' && grep -q '^incus start web' "$LOG" && [ ! -e "$WORK/live$WORK/incus/web/rootfs/srv/app/conf" ]; then
    pass "apply exits $code: final, the Bash restore did not run, the container was started"
  else fail "apply exits $code (rc $RC)"; echo "$OUT" | head -n 8; fi
done

# the off-site repository is not a folder: the old code, neither plan nor apply is called
fresh
HOBNIX_BIN=$BIN/hobnix restore --repo offsite
if [ "$(grep -c '^plan\|^apply' "$MARK")" = 0 ]; then pass "--repo offsite: plan and apply are not called"
else fail "--repo offsite called the Rust parts"; fi

# the dry run: the plan text is the same through Rust and through the old code
fresh
HOBNIX_BIN="" PATH=$PATH_SOLO restore --dry-run; OLDOUT=$OUT
FAKE_PLAN_OUT='snapshot\tcccc0000\nsize\t2048' HOBNIX_BIN=$BIN/hobnix restore --dry-run
if [ "$OUT" = "$OLDOUT" ] && has 'Dry run: nothing was changed' && ! grep -q '^recipe\|^incus \(stop\|start\)' "$LOG"; then pass "dry run: the output is the same through Rust and through the old code"
else fail "dry run differs"; diff <(echo "$OLDOUT") <(echo "$OUT") | head -n 8; fi

if [ -n "$REAL_BIN" ]; then   # without the binary only the cases above run (a shard has none, and a skip fails there)
  # newest partial wins; the argv of restic is exactly as before; the restic text is on the screen; the size shows
  fresh
  printf '[{"id":"aaaa0000","time":"2026-01-01T00:00:00Z","tags":["ct:web","partial"]},{"id":"dddd0000","time":"2026-03-01T00:00:00Z","tags":["ct:web","partial"]},{"id":"bbbb0000","time":"2026-02-01T00:00:00Z","tags":["ct:web","partial"]}]' > "$WORK/snapshots.json"
  HOBNIX_BIN=$REAL_BIN restore
  if [ "$RC" -eq 0 ] && [ "$(restic_restores)" = 1 ] && grep -qxF "restic -r $WORK/repo --password-file $WORK/state/restic-password restore dddd0000 --target $WORK/live --include $WORK/incus/web/rootfs" "$LOG" \
     && grep -qxF "restic -r $WORK/repo --password-file $WORK/state/restic-password stats --mode restore-size --json dddd0000" "$LOG" && has 'restic says: restoring' && has 'newest backup (2.0K)' && has 'recipe run, backed-up parts put back'; then
    pass "real binary: the newest partial wins, restic runs once with the exact argv"
  else fail "real binary (rc $RC)"; echo "$OUT" | head -n 12; cat "$LOG"; fi
  # the newest snapshot is not partial: none, even with an older partial one
  fresh
  printf '[{"id":"aaaa0000","time":"2026-01-01T00:00:00Z","tags":["ct:web","partial"]},{"id":"bbbb0000","time":"2026-02-01T00:00:00Z","tags":["ct:web"]}]' > "$WORK/snapshots.json"
  HOBNIX_BIN=$REAL_BIN restore
  if [ "$RC" -ne 0 ] && has 'web has no partial backup' && ! grep -q '^recipe\|^incus \(stop\|start\)\|restic .* restore ' "$LOG"; then pass "real binary: the newest is not partial, so none (the older partial one is not used)"
  else fail "real binary, newest not partial (rc $RC)"; echo "$OUT" | head -n 6; fi
  fresh; printf '[]' > "$WORK/snapshots.json"
  HOBNIX_BIN=$REAL_BIN restore
  if [ "$RC" -ne 0 ] && has 'web has no partial backup'; then pass "real binary: no snapshot, none"
  else fail "real binary, no snapshot (rc $RC)"; fi
  # a size restic cannot tell: the plan shows 0 as before
  fresh; : > "$WORK/stats-fail"
  HOBNIX_BIN=$REAL_BIN restore --dry-run
  if [ "$RC" -eq 0 ] && has 'put these back from the newest backup' && has 'Dry run'; then pass "real binary: no size, the dry run still shows the plan"
  else fail "real binary, no size (rc $RC)"; echo "$OUT" | head -n 6; fi
  # restic restores nothing: the missing path is named
  fresh; : > "$WORK/restic-nothing"
  HOBNIX_BIN=$REAL_BIN restore
  if [ "$RC" -ne 0 ] && has '/srv/app: not in the backup' && has 'Not everything came back' && [ "$(restic_restores)" = 1 ] && grep -q '^incus start web' "$LOG"; then pass "real binary: a path that is not there is named, the container is started"
  else fail "real binary, missing (rc $RC)"; echo "$OUT" | head -n 8; fi
  # a failing restic is final: restic ran once, the container is started
  fresh; echo 1 > "$WORK/restic-rc"
  HOBNIX_BIN=$REAL_BIN restore
  if [ "$RC" -ne 0 ] && [ "$(restic_restores)" = 1 ] && has 'Not everything came back' && grep -q '^incus start web' "$LOG"; then pass "real binary: a failing restic is final, restic ran once"
  else fail "real binary, restic fails (rc $RC)"; echo "$OUT" | head -n 8; fi
  # apply refused before restic starts: exit 3 and no restic call
  fresh
  rc=0; "$REAL_BIN" backup-restore-ct apply --repo "$WORK/nope" --password-file "$ST/restic-password" --snapshot cccc0000 --target "$WORK/live" --root /r >/dev/null 2>&1 || rc=$?
  [ "$rc" -eq 3 ] && [ ! -s "$LOG" ] && pass "apply on a folder that is no repository: exit 3, restic not called" || fail "apply refusal (rc $rc)"
  rc=0; "$REAL_BIN" backup-restore-ct apply --repo "$WORK/repo" --password-file "$ST/restic-password" --snapshot latest --target "$WORK/live" --root /r >/dev/null 2>&1 || rc=$?
  [ "$rc" -eq 3 ] && [ ! -s "$LOG" ] && pass "apply with a snapshot that is not an id: exit 3, restic not called" || fail "apply bad snapshot (rc $rc)"
  printf '[]' > "$WORK/snapshots.json"
  out=$("$REAL_BIN" backup-restore-ct plan --repo "$WORK/repo" --password-file "$ST/restic-password" --ct web 2>/dev/null); rc=$?
  [ "$rc" -eq 0 ] && [ "$out" = none ] && pass "plan prints none for an empty list" || fail "plan none output ($rc): $out"
fi
finish

#!/usr/bin/env bash
# `hs backup restore <snapshot|latest> <path>` (#1443): the checks and the restic call run in `hobnix backup-restore check|apply`, the old Bash code
# is the way back ONLY while nothing has changed. The fallback rule: a missing hobnix or a failing `check` runs the old guards; `apply` runs once, and
# after it has started a failure is final (the Bash restic call never runs after it). The table of guard cases runs through the Bash guard and
# through `hobnix backup-restore check` and the verdicts must be identical. The cases with a real binary run when HOBNIX_REAL_BIN names one (the `rust`
# job of CI does). restic is a stand-in that logs its calls. No root, no disk, no real restic.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en TZ=UTC LC_ALL=C HS_BACKUP_NO_MOUNT=1 HS_AUDIT_OFF=1
unset HS_CALLER HS_BACKUP_YES
ST=$WORK/state BULKD=$WORK/bulk
export HS_STATE_DIR=$ST HS_BACKUP_REPO=$WORK/repo HS_BULK=$BULKD HS_EXT_STATE_DIR=$WORK/pub HS_PRIVATE_DIR=$WORK/priv HS_BACKUP_MOUNT=$WORK/mnt
export HS_VAULT_DIR=$WORK/vault HS_LIVE_LOG=$WORK/live.log LOG=$WORK/calls.log MARK=$WORK/marks

REAL_BIN=${HOBNIX_REAL_BIN:-}
[ -z "$REAL_BIN" ] || [ -x "$REAL_BIN" ] || { fail "HOBNIX_REAL_BIN is not executable: $REAL_BIN"; REAL_BIN=; }

BIN=$WORK/bin; mkdir -p "$BIN"
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/systemctl"
# the real binary clears the environment: what the stand-in does is in files, not variables
cat > "$BIN/restic" <<FAKE
#!/usr/bin/env bash
echo "restic \$*" >> "$LOG"
args=("\$@"); target="" inc=""
for ((i = 0; i < \${#args[@]}; i++)); do
  case "\${args[\$i]}" in --target) target=\${args[\$((i + 1))]} ;; --include) inc=\${args[\$((i + 1))]} ;; esac
done
case " \$* " in *" restore "*)
  echo "restic says: restoring"
  [ -e "$WORK/restic-nothing" ] || [ "\$target" = / ] || { mkdir -p "\$target\$(dirname "\$inc")"; : > "\$target\$inc"; }
  [ ! -s "$WORK/restic-rc" ] || exit "\$(cat "$WORK/restic-rc")" ;;
esac
exit 0
FAKE
printf '#!/usr/bin/env bash\necho "chown $*" >> "%s"\n' "$LOG" > "$BIN/chown"
# a hobnix that answers `check` as the case says and runs `apply` as the case says: it leaves a mark, then exits with FAKE_APPLY_RC
cat > "$BIN/hobnix" <<'FAKE'
#!/usr/bin/env bash
case "$1 $2" in
  "backup-restore check") echo "check" >> "$MARK"; [ "${FAKE_CHECK_RC:-0}" -eq 0 ] || exit "$FAKE_CHECK_RC"; printf '%b\n' "${FAKE_CHECK_OUT:-ok}" ;;
  "backup-restore apply") echo "apply" >> "$MARK"; printf '%b\n' "${FAKE_APPLY_OUT:-restored\tyes}"; exit "${FAKE_APPLY_RC:-0}" ;;
  *) exit 0 ;;
esac
FAKE
chmod +x "$BIN"/*
export PATH=$BIN:$PATH

fresh() {
  rm -rf "${WORK:?}/restic-rc" "${WORK:?}/restic-nothing" "${WORK:?}/state" "${WORK:?}/repo" "${WORK:?}/bulk" "${WORK:?}/to" "$MARK" "$LOG"
  mkdir -p "$WORK/state" "$WORK/repo" "$WORK/bulk/shares/restored" "$WORK/to"
  : > "$WORK/repo/config"; echo secret > "$WORK/state/restic-password"
  : > "$MARK"; : > "$LOG"
}
RC=0; OUT=""
# the cases run as after the typed path (HS_BACKUP_YES: a restore to / asks for it otherwise); `ask_restore <typed line> <args>` runs the prompt itself
restore() { RC=0; OUT=$(HS_BACKUP_YES=1 bash "$SCRIPTS/backup.sh" restore "$@" 2>&1 </dev/null) || RC=$?; }
ask_restore() { local typed=$1; shift; RC=0; OUT=$(printf '%s\n' "$typed" | bash "$SCRIPTS/backup.sh" restore "$@" 2>&1) || RC=$?; }
has() { grep -q "$1" <<<"$OUT"; }
restic_restores() { grep -c '^restic .* restore ' "$LOG" || true; }
solo=$WORK/solo; mkdir -p "$solo"; ln -sf "$BIN/restic" "$BIN/chown" "$BIN/systemctl" "$solo/"   # a PATH without the fake hobnix
PATH_SOLO=$solo:/usr/bin:/bin

# no hobnix at all: the old code does everything (checks, restic, the owners)
fresh
HOBNIX_BIN="" PATH=$PATH_SOLO restore latest /data/a.txt --to "$WORK/to"
if [ "$RC" -eq 0 ] && [ "$(restic_restores)" = 1 ] && [ ! -s "$MARK" ] && has 'Restored into' && grep -q "^chown -R adminuser:users $WORK/to/data/a.txt" "$LOG"; then pass "no hobnix: the old code restores"
else fail "no hobnix (rc $RC)"; echo "$OUT" | head -n 12; fi

# check fails (exit 1, or a line of another shape): the old guards run, apply is never called
for how in "FAKE_CHECK_RC=1" "FAKE_CHECK_OUT=whatever" "FAKE_CHECK_OUT=refused\\tnew_code\\t-"; do
  fresh
  env "$how" HOBNIX_BIN=$BIN/hobnix bash "$SCRIPTS/backup.sh" restore latest /data/a.txt --to "$WORK/to" > "$WORK/out" 2>&1 </dev/null && RC=0 || RC=$?
  if [ "$RC" -eq 0 ] && [ "$(cat "$MARK")" = check ] && [ "$(restic_restores)" = 1 ] && grep -q 'Restored into' "$WORK/out"; then pass "check unusable ($how): the old guards and restic run, apply is not called"
  else fail "check unusable ($how) (rc $RC): $(tr '\n' ' ' < "$MARK")"; fi
done

# check refuses: the sentence of the old code, nothing else runs (no apply, no restic)
fresh
FAKE_CHECK_OUT='refused\tpattern_or_dot\t-' HOBNIX_BIN=$BIN/hobnix restore latest '/data/*' --to "$WORK/to"
if [ "$RC" -ne 0 ] && has "Not restored: '/data/\*' has a pattern or a dot part" && [ "$(cat "$MARK")" = check ] && [ ! -s "$LOG" ]; then pass "check refuses: the old sentence, apply and restic stay out"
else fail "check refuses (rc $RC)"; echo "$OUT" | head -n 6; fi
fresh
FAKE_CHECK_OUT='refused\tstate_overlap\t/var/lib/hs-ext/x' HOBNIX_BIN=$BIN/hobnix restore latest /var/lib/hs-ext/x --to /
if [ "$RC" -ne 0 ] && has 'Not restored in place: /var/lib/hs-ext/x would write into the state folder' && [ ! -s "$LOG" ]; then pass "check refuses a state overlap with the place Rust resolved"
else fail "state overlap sentence (rc $RC)"; echo "$OUT" | head -n 6; fi

# apply done: the Bash restic call does not run, the messages and the owners come from Bash
fresh
HOBNIX_BIN=$BIN/hobnix restore latest /data/a.txt --to "$WORK/to"
if [ "$RC" -eq 0 ] && [ "$(cat "$MARK")" = $'check\napply' ] && [ "$(restic_restores)" = 0 ] && has 'Restored into' && grep -q "^chown -R adminuser:users $WORK/to/data/a.txt" "$LOG"; then
  pass "apply done: Bash shows the messages and sets the owners, its restic call stays out"
else fail "apply done (rc $RC)"; echo "$OUT" | head -n 12; fi

# apply done but nothing was restored: the old sentence
fresh
FAKE_APPLY_OUT='restored\tno' HOBNIX_BIN=$BIN/hobnix restore latest /data/a.txt --to "$WORK/to"
if [ "$RC" -ne 0 ] && has "Nothing restored: '/data/a.txt' is not in that snapshot" && [ "$(restic_restores)" = 0 ] && ! has 'Restored into'; then pass "apply says nothing was restored: the old sentence"
else fail "nothing restored (rc $RC)"; echo "$OUT" | head -n 6; fi

# apply refused before restic started (exit 3), or not runnable (126, 127): the Bash restic call runs, once
for code in 3 126 127; do
  fresh
  FAKE_APPLY_RC=$code HOBNIX_BIN=$BIN/hobnix restore latest /data/a.txt --to "$WORK/to"
  if [ "$RC" -eq 0 ] && [ "$(restic_restores)" = 1 ] && [ "$(grep -c apply "$MARK")" = 1 ] && has 'Restored into'; then pass "apply exits $code: the Bash restic call runs after it"
  else fail "apply exits $code (rc $RC)"; echo "$OUT" | head -n 6; fi
done

# THE RULE: apply failed after it started (exit 1, or anything but 3, 126, 127): final, the Bash restic call never runs
for code in 1 2 101; do
  fresh
  FAKE_APPLY_RC=$code HOBNIX_BIN=$BIN/hobnix restore latest /data/a.txt --to "$WORK/to"
  if [ "$RC" -ne 0 ] && [ "$(grep -c apply "$MARK")" = 1 ] && [ "$(restic_restores)" = 0 ] && ! has 'Restored into' && [ ! -e "$WORK/to/data/a.txt" ] && ! grep -q '^chown' "$LOG"; then
    pass "apply exits $code: a final failure, the Bash restic call did not run (no restic call, no files, no chown)"
  else fail "apply exits $code (rc $RC)"; echo "$OUT" | head -n 8; cat "$LOG"; fi
done
fresh
FAKE_APPLY_OUT='garbage' HOBNIX_BIN=$BIN/hobnix restore latest /data/a.txt --to "$WORK/to"
if [ "$RC" -ne 0 ] && [ "$(restic_restores)" = 0 ]; then pass "apply ends 0 with an unknown line: final, the Bash restic call does not run"
else fail "apply with an unknown line (rc $RC)"; fi

# the off-site repository is not a folder: Bash restic, apply is not called
fresh
HOBNIX_BIN=$BIN/hobnix restore latest /data/a.txt --to "$WORK/to" --repo offsite
if [ "$(grep -c apply "$MARK")" = 0 ]; then pass "--repo offsite: apply is not called"
else fail "--repo offsite called apply"; fi

# a restore in place (--to /) shows the plan and asks for the path BEFORE the repository is opened or restic runs (ADR 0036); other targets ask nothing
in_place_cases() {   # in_place_cases <label> <HOBNIX_BIN value>
  local label=$1 bin=$2
  fresh; HOBNIX_BIN=$bin ask_restore wrong latest $WORK/to --to /
  if [ "$RC" -ne 0 ] && has 'Restore in place' && has "This overwrites the files at $WORK/to on this server" && has 'cancelled' && [ "$(restic_restores)" = 0 ] && ! grep -q '^chown' "$LOG" && ! grep -q apply "$MARK"; then
    pass "$label: --to / with a wrong path cancels, restic is not called"
  else fail "$label: --to / wrong path (rc $RC)"; echo "$OUT" | head -n 8; fi
  fresh; RC=0; OUT=$(HOBNIX_BIN=$bin bash "$SCRIPTS/backup.sh" restore latest $WORK/to --to / 2>&1 </dev/null) || RC=$?
  if [ "$RC" -ne 0 ] && has 'cancelled' && [ "$(restic_restores)" = 0 ]; then pass "$label: --to / without a terminal and without HS_BACKUP_YES is refused"
  else fail "$label: --to / no terminal (rc $RC)"; fi
  fresh; HOBNIX_BIN=$bin ask_restore $WORK/to latest $WORK/to --to /
  if [ "$RC" -eq 0 ] && { [ "$(restic_restores)" = 1 ] || grep -q apply "$MARK"; } && has 'Restore in place' && has 'latest (tag shares)'; then pass "$label: --to / with the right path restores"
  else fail "$label: --to / right path (rc $RC)"; echo "$OUT" | head -n 8; fi
  fresh; HOBNIX_BIN=$bin restore latest $WORK/to --to /
  if [ "$RC" -eq 0 ] && ! has 'Restore in place'; then pass "$label: HS_BACKUP_YES skips the plan and the prompt"
  else fail "$label: --to / HS_BACKUP_YES (rc $RC)"; fi
  fresh; RC=0; OUT=$(HOBNIX_BIN=$bin bash "$SCRIPTS/backup.sh" restore latest /data/a.txt --to "$WORK/to" 2>&1 </dev/null) || RC=$?
  if [ "$RC" -eq 0 ] && ! has 'Restore in place' && ! has 'Type '; then pass "$label: another target asks nothing"
  else fail "$label: another target (rc $RC)"; echo "$OUT" | head -n 6; fi
}
HOBNIX_BIN="" PATH=$PATH_SOLO in_place_cases "no hobnix" ""
in_place_cases "fake hobnix" "$BIN/hobnix"

# every spelling of / is a restore in place: the path is asked for, restic gets --target /, no chown (#2004)
root_spelling_cases() {   # root_spelling_cases <label> <HOBNIX_BIN value> <PATH value>
  local label=$1 bin=$2 path=$3 to up
  ln -sfn / "$WORK/rootlink"
  up=$WORK; while [ "$up" != / ]; do up=$(dirname "$up"); done   # depth of $WORK, to climb to / with ..
  up=$WORK$(printf '%s' "$WORK" | sed 's#/[^/]*#/..#g')
  for to in / // /. "$up" "$WORK/rootlink"; do
    fresh; HOBNIX_BIN=$bin PATH=$path ask_restore wrong latest /srv/other --to "$to"
    if [ "$RC" -ne 0 ] && has 'Restore in place' && has 'cancelled' && [ "$(restic_restores)" = 0 ] && ! grep -q apply "$MARK"; then
      pass "$label: --to $to asks for the path like --to /"
    else fail "$label: --to $to wrong path (rc $RC)"; echo "$OUT" | head -n 8; fi
    fresh; HOBNIX_BIN=$bin PATH=$path restore latest /srv/other --to "$to"
    # / itself does not hold the file here, so a run ends "Nothing restored"; what counts is the target and that no owner changes
    if ! grep -q '^chown' "$LOG" && { grep -q '^restic .* restore .* --target / ' "$LOG" || grep -q apply "$MARK"; }; then
      pass "$label: --to $to restores with target / and no chown"
    else fail "$label: --to $to in place (rc $RC)"; echo "$OUT" | head -n 8; cat "$LOG"; fi
  done
  # a restore that finds its file: still no chown
  fresh; HOBNIX_BIN=$bin PATH=$path restore latest "$WORK/to" --to //
  if [ "$RC" -eq 0 ] && has 'Restored into / ' && has 'Owners kept' && ! grep -q '^chown' "$LOG"; then pass "$label: --to // keeps the owners"
  else fail "$label: --to // owners (rc $RC)"; echo "$OUT" | head -n 8; cat "$LOG"; fi
  # a value that cannot be resolved is refused before anything runs
  fresh; HOBNIX_BIN=$bin PATH=$path restore latest /data/a.txt --to ""
  if [ "$RC" -ne 0 ] && has 'could not be resolved' && [ ! -s "$LOG" ] && [ ! -s "$MARK" ]; then pass "$label: an unresolvable --to is refused"
  else fail "$label: unresolvable --to (rc $RC)"; echo "$OUT" | head -n 6; fi
  # a normal folder written with extra slashes and .. is used resolved, and owned by the admin account as before
  fresh; HOBNIX_BIN=$bin PATH=$path restore latest /data/a.txt --to "$WORK//state/../to/."
  if [ "$RC" -eq 0 ] && ! has 'Restore in place' && has "Restored into $WORK/to " && grep -q "^chown -R adminuser:users $WORK/to/data/a.txt" "$LOG"; then
    pass "$label: a normal folder is resolved and behaves as before"
  else fail "$label: normal folder (rc $RC)"; echo "$OUT" | head -n 8; cat "$LOG"; fi
}
root_spelling_cases "no hobnix" "" "$PATH_SOLO"
root_spelling_cases "fake hobnix" "$BIN/hobnix" "$PATH"

if [ -n "$REAL_BIN" ]; then   # without the binary only the cases above run (a shard has none, and a skip fails there)
  # the table of guard cases: the Bash guard and `hobnix backup-restore check` say the same
  L=$WORK/links; mkdir -p "$L" "$WORK/pub" "$WORK/priv/hs-ext" "$WORK/other" "$WORK/to" "$WORK/state"
  ln -sfn "$WORK/pub" "$L/into-pub"; ln -sfn ../pub "$L/relative"; ln -sfn "$WORK/priv/hs-ext/new" "$L/dangling"; ln -sfn "$L/loop" "$L/loop"
  ln -sfn "$WORK/pub" "$L/to-pub"; ln -sfn "$WORK/pub" "$WORK/rel-pub"; ln -sfn "$WORK/to" "$WORK/rel-ok"; ln -sfn "$WORK/other" "$L/other"
  ln -sfn "$WORK/priv" "$L/to-priv"; ln -sfn "$WORK/state" "$L/to-state"
  # the functions of backup.sh that make the verdict, with the sentences replaced by the code
  guard_src=$(sed -n '/^path_within() {/,/^}/p;/^restore_guard_state() {/,/^}/p' "$SCRIPTS/backup.sh")
  bash_verdict() {   # <to> <path>: ok | refused <code> <place>
    ( export STATE=${TSTATE-$ST} EXT_PUB=$HS_EXT_STATE_DIR EXT_PRIV=$HS_PRIVATE_DIR/hs-ext
      restore_refuse() { printf 'refused %s %s\n' "$1" "${6:--}"; exit 0; }
      eval "$guard_src"
      restore_guard_state "$1" "$2" 2>/dev/null && echo ok )
  }
  rust_verdict() {
    "$REAL_BIN" backup-restore check --snapshot latest --tag shares --target "$1" --path "$2" --state-dir "${TSTATE-$ST}" --ext-pub "$HS_EXT_STATE_DIR" --ext-priv "$HS_PRIVATE_DIR/hs-ext" | tr '\t' ' ' | sed 's/^refused \([a-z_]*\) -$/refused \1 -/'
  }
  cases=(
    "$WORK/to|/data/a.txt" "/|/srv/other" "$WORK/to|/" "$WORK/to|/a/.hidden" "$WORK/to|/a/b." "$WORK/to|/a/..b" "$WORK/to|/a/b/"
    "$WORK/to|data/a" "$WORK/to|" "$WORK/to|./a" "$WORK/to|*" "$WORK/to|a/b"
    "$WORK/to|/a/*" "$WORK/to|/a/?" "$WORK/to|/a/[x]" "$WORK/to|/a\\b" "$WORK/to|/a/./b" "$WORK/to|/a/../b" "$WORK/to|/a//b" "$WORK/to|/a/." "$WORK/to|/a/.." "/|//a" "/|/." "/|/.."
    "/|$WORK/pub" "/|$WORK/pub/x" "/|$WORK/priv" "/|$WORK/priv/hs-ext" "/|$WORK/priv/hs-ext/y" "/|$WORK/state" "/|$WORK/state/x" "/|$WORK" "/|/" "/|$WORK/other/x" "/|/tmp"
    "$WORK/pub|/f" "$WORK/priv|/f" "$WORK/priv|/hs-ext/f" "$WORK/state|/f" "$L/to-pub|/f" "$L/to-pub|/f/g" "$L/to-priv|/hs-ext" "$L/to-state|/x" "$WORK/to/../pub|/f" "$WORK/state/../pub|/x" "$WORK/to//|/f" "$WORK//pub|/f"
    "/|$L/into-pub/f" "/|$L/relative/f" "/|$L/dangling/f" "/|$L/other/x" "/|$L/into-pub" "/|$L/to-pub" "$WORK/to|$L/into-pub/f"
    "rel-pub|/f" "rel-ok|/f" "rel-ok|/../pub" "$WORK/rel-pub|/g" "$WORK/rel-ok|/g"
  )
  bad=0
  for c in "${cases[@]}"; do
    to=${c%%|*} path=${c#*|}
    b=$(cd "$WORK" && bash_verdict "$to" "$path"); r=$(cd "$WORK" && rust_verdict "$to" "$path")
    [ "$b" = "$r" ] || { fail "verdicts differ for --to '$to' '$path': bash '$b', rust '$r'"; bad=1; }
  done
  [ "$bad" -eq 1 ] || pass "${#cases[@]} guard cases: the Bash guard and the Rust check give identical verdicts"
  # the table is not trivial: both kinds of verdict, and every refusal code of the guard, occur
  seen=$(for c in "${cases[@]}"; do (cd "$WORK" && rust_verdict "${c%%|*}" "${c#*|}"); done | awk '{print $1 " " $2}' | sort -u | tr '\n' ',')
  case $seen in *"ok "*"refused not_full_path"*"refused pattern_or_dot"*"refused state_overlap"*) pass "the table covers ok, not_full_path, pattern_or_dot and state_overlap" ;; *) fail "the table lacks verdicts: $seen" ;; esac
  # a state folder that cannot be resolved (an empty name)
  b=$(cd "$WORK" && TSTATE="" bash_verdict "$WORK/to" /a); r=$(cd "$WORK" && TSTATE="" rust_verdict "$WORK/to" /a)
  [ "$b" = "$r" ] && [ "$b" = "refused unresolved_state -" ] && pass "an empty state folder: unresolved_state in both" || fail "empty state folder: bash '$b', rust '$r'"
  # a loop of links: the versions of `realpath -m` differ (some leave it as written, some fail), so the Rust check always refuses (fail closed);
  # the Bash guard of this machine says the same or ok, never a refusal of another kind
  b=$(cd "$WORK" && bash_verdict / "$L/loop/f"); r=$(cd "$WORK" && rust_verdict / "$L/loop/f")
  [ "$r" = "refused unresolved_place -" ] && pass "a loop of links: refused by the Rust check" || fail "loop of links: rust '$r'"
  case $b in "refused unresolved_place -"|"ok") pass "a loop of links: the Bash guard of this machine says '$b' (never stricter than the Rust check, never another refusal)" ;; *) fail "loop of links: bash '$b'" ;; esac
  # the shapes the Bash guard does not look at (snapshot, tag, target)
  for c in "nope|shares|$WORK/to|bad_snapshot" "latest|-x|$WORK/to|bad_tag" "latest|shares|$WORK/nowhere|no_target" "abcd1234:/x|shares|$WORK/to|bad_snapshot" "latest|shares||no_target"; do
    IFS='|' read -r s t d code <<<"$c"
    got=$("$REAL_BIN" backup-restore check --snapshot "$s" --tag "$t" --target "$d" --path /a --state-dir "$ST" --ext-pub "$HS_EXT_STATE_DIR" --ext-priv "$HS_PRIVATE_DIR/hs-ext")
    [ "$got" = "$(printf 'refused\t%s\t-' "$code")" ] && pass "check: $code" || fail "check $code: $got"
  done

  # end to end, the whole output of a refusal is the same with the old code and with the binary
  for c in "latest|shares|$WORK/to|/a/*" "latest|shares|/|$WORK/pub/x" "latest|shares|$WORK/to|rel" "nope|shares|$WORK/to|/a" "latest|-x|$WORK/to|/a" "latest|shares|$WORK/nowhere|/a" "latest|shares|/|$L/into-pub/f"; do
    IFS='|' read -r s t d p <<<"$c"
    fresh; mkdir -p "$L"
    HOBNIX_BIN="" PATH=$PATH_SOLO restore "$s" "$p" --tag "$t" --to "$d"; old=$OUT; old_rc=$RC
    HOBNIX_BIN=$REAL_BIN restore "$s" "$p" --tag "$t" --to "$d"
    if [ "$old_rc" -ne 0 ] && [ "$RC" -eq "$old_rc" ] && [ "$OUT" = "$old" ] && [ "$(restic_restores)" = 0 ]; then pass "end to end, the same refusal: $t $d $p"
    else fail "end to end ($c): old rc $old_rc '$old', new rc $RC '$OUT'"; fi
  done

  # the real binary: restic gets exactly this argv, the owners are set by Bash, restic's text reaches the terminal
  fresh
  HOBNIX_BIN=$REAL_BIN restore latest /data/a.txt --to "$WORK/to"
  if [ "$RC" -eq 0 ] && [ "$(cat "$LOG" | grep -c '^restic ')" -ge 1 ] \
    && grep -qxF "restic -r $WORK/repo --password-file $WORK/state/restic-password restore latest --tag shares --target $WORK/to --include /data/a.txt" "$LOG" \
    && [ "$(restic_restores)" = 1 ] && [ -e "$WORK/to/data/a.txt" ] && has 'restic says: restoring' && has 'Restored into' && grep -q "^chown -R adminuser:users $WORK/to/data/a.txt" "$LOG"; then
    pass "real binary: restic gets exactly restore <snapshot> --tag --target --include, once; the owners follow"
  else fail "real binary (rc $RC)"; echo "$OUT" | head -n 8; cat "$LOG"; fi
  # --tag and a snapshot id
  fresh
  HOBNIX_BIN=$REAL_BIN restore 0123abcd /data/a.txt --tag ct:web --to "$WORK/to" --keep-owner
  if [ "$RC" -eq 0 ] && grep -qxF "restic -r $WORK/repo --password-file $WORK/state/restic-password restore 0123abcd --tag ct:web --target $WORK/to --include /data/a.txt" "$LOG" && ! grep -q '^chown' "$LOG" && has 'Owners kept'; then
    pass "real binary: tag, snapshot id and --keep-owner"
  else fail "real binary, tag and id (rc $RC)"; echo "$OUT" | head -n 8; fi
  in_place_cases "real binary" "$REAL_BIN"
  # in place: restic runs with --target /, no chown, the check lets an unrelated path pass
  fresh
  HOBNIX_BIN=$REAL_BIN restore latest /srv/other --to /
  if grep -qxF "restic -r $WORK/repo --password-file $WORK/state/restic-password restore latest --tag shares --target / --include /srv/other" "$LOG" && ! grep -q '^chown' "$LOG"; then pass "real binary: --to / runs restic once with --target /, no chown"
  else fail "real binary --to / (rc $RC)"; echo "$OUT" | head -n 8; fi
  # restic restores nothing: the old sentence
  fresh; : > "$WORK/restic-nothing"
  HOBNIX_BIN=$REAL_BIN restore latest /data/a.txt --to "$WORK/to"
  if [ "$RC" -ne 0 ] && has "Nothing restored: '/data/a.txt' is not in that snapshot" && ! grep -q '^chown' "$LOG"; then pass "real binary: nothing restored, the old sentence, no chown"
  else fail "real binary, nothing restored (rc $RC)"; echo "$OUT" | head -n 6; fi
  # a failing restic is final: restic ran once, no second call, no owners
  fresh; echo 1 > "$WORK/restic-rc"
  HOBNIX_BIN=$REAL_BIN restore latest /data/a.txt --to "$WORK/to"
  if [ "$RC" -ne 0 ] && [ "$(restic_restores)" = 1 ] && ! has 'Restored into' && ! grep -q '^chown' "$LOG"; then pass "real binary: a failing restic is final, restic ran once"
  else fail "real binary, restic fails (rc $RC)"; echo "$OUT" | head -n 8; fi
  # apply refused before restic starts: exit 3 and no restic call
  fresh
  rc=0; "$REAL_BIN" backup-restore apply --repo "$WORK/nope" --password-file "$ST/restic-password" --snapshot latest --tag shares --target "$WORK/to" --path /a >/dev/null 2>&1 || rc=$?
  [ "$rc" -eq 3 ] && [ ! -s "$LOG" ] && pass "apply on a folder that is no repository: exit 3, restic not called" || fail "apply refusal (rc $rc)"
  rc=0; "$REAL_BIN" backup-restore apply --repo "$WORK/repo" --password-file "$ST/restic-password" --snapshot latest --tag shares --target "$WORK/to" --path a >/dev/null 2>&1 || rc=$?
  [ "$rc" -eq 3 ] && [ ! -s "$LOG" ] && pass "apply with a relative path: exit 3, restic not called" || fail "apply relative path (rc $rc)"
fi
finish

#!/usr/bin/env bash
# `hs backup init` (#1443): the safety check before the disk is erased runs in `hobnix backup-init check`, the old lsblk and jq check is the way back when
# `check` is missing or fails. The erasing (wipefs, mkfs, password, restic init), the plan and the typed name stay Bash. The recorded lsblk outputs
# (tests/fixtures/backup-init/) run through the old jq program and through `check` and the verdicts must be identical. The cases with a real binary run when
# HOBNIX_REAL_BIN names one (the `rust` job of CI does). lsblk is a stand-in that prints a fixture. No root, no disk.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en TZ=UTC LC_ALL=C HS_AUDIT_OFF=1
unset HS_CALLER HS_BACKUP_YES
FIX=$(cd "$(dirname "$0")" && pwd)/fixtures/backup-init
export HS_STATE_DIR=$WORK/state LOG=$WORK/calls.log FIXTURE=$WORK/fixture.json MARK=$WORK/marks
mkdir -p "$WORK/state"

REAL_BIN=${HOBNIX_REAL_BIN:-}
[ -z "$REAL_BIN" ] || [ -x "$REAL_BIN" ] || { fail "HOBNIX_REAL_BIN is not executable: $REAL_BIN"; REAL_BIN=; }

BIN=$WORK/bin; mkdir -p "$BIN"
# lsblk prints the fixture; the real binary clears the environment, so the fixture path is baked in
cat > "$BIN/lsblk" <<FAKE
#!/usr/bin/env bash
case "\$1" in -J) cat "$FIXTURE" ;; *) echo "sdb 1G Fake" ;; esac
FAKE
for tool in restic mkfs.ext4 wipefs; do
  printf '#!/usr/bin/env bash\necho "%s $*" >> "%s"\nexit 0\n' "$tool" "$LOG" > "$BIN/$tool"
done
# a hobnix that answers `check` as the case says
cat > "$BIN/hobnix" <<'FAKE'
#!/usr/bin/env bash
case "$1 $2" in
  "backup-init check") echo "check" >> "$MARK"; [ "${FAKE_CHECK_RC:-0}" -eq 0 ] || exit "$FAKE_CHECK_RC"; printf '%b\n' "${FAKE_CHECK_OUT:-ok}" ;;
  *) exit 0 ;;
esac
FAKE
chmod +x "$BIN"/*
export PATH=$BIN:$PATH
solo=$WORK/solo; mkdir -p "$solo"; for t in lsblk restic mkfs.ext4 wipefs; do ln -sf "$BIN/$t" "$solo/$t"; done   # a PATH without the fake hobnix
PATH_SOLO=$solo:/usr/bin:/bin

# the old jq program, taken from backup.sh itself
bash_src=$(sed -n '/^init_check_bash() {/,/^}/p' "$SCRIPTS/backup.sh")
bash_verdict() {   # prints ok or "refused<TAB>paths", as the old check decides
  local out
  out=$( eval "$bash_src"; init_check_bash /dev/sdb )
  if [ -z "$out" ]; then echo ok; else printf 'refused\t%s\n' "$out"; fi
}

RC=0; OUT=""
init() { RC=0; OUT=$(bash "$SCRIPTS/backup.sh" init "$@" 2>&1 </dev/null) || RC=$?; }
has() { grep -q "$1" <<<"$OUT"; }
erased() { grep -cE '^(wipefs|mkfs.ext4) ' "$LOG" || true; }

if [ -n "$REAL_BIN" ]; then   # without the binary only the cases below the loop run (a shard has none, and a skip fails there)
  seen=""
  for f in "$FIX"/*.json; do
    cp "$f" "$FIXTURE"
    b=$(bash_verdict); r=$("$REAL_BIN" backup-init check --device /dev/sdb)
    [ "$b" = "$r" ] || fail "verdicts differ for $(basename "$f"): bash '$b', rust '$r'"
    seen="$seen$(cut -f1 <<<"$r") "
  done
  n=$(find "$FIX" -name '*.json' | wc -l)
  pass "$n recorded lsblk outputs: the old jq program and the Rust check say the same"
  case $seen in *ok*refused*|*refused*ok*) pass "the table has both verdicts" ;; *) fail "the table is trivial: $seen" ;; esac
  cp "$FIX/nested-order.json" "$FIXTURE"
  [ "$("$REAL_BIN" backup-init check --device /dev/sdb)" = $'refused\t/dev/sdb1 /dev/sdb1p /dev/sdb2 /dev/sdb3' ] && pass "paths in tree order, joined by a space" || fail "tree order"
  # odd answers: the check fails (exit 1, no line) so that the old check runs
  for text in '' '{' '[]' '{}' '{"blockdevices":null}' '{"blockdevices":["x"]}'; do
    printf '%s' "$text" > "$FIXTURE"
    rc=0; out=$("$REAL_BIN" backup-init check --device /dev/sdb 2>/dev/null) || rc=$?
    [ "$rc" -ne 0 ] && [ -z "$out" ] && pass "unreadable lsblk answer '$text': exit $rc, no verdict" || fail "unreadable answer '$text' (rc $rc, out '$out')"
  done
  rc=0; PATH=/nonexistent "$REAL_BIN" backup-init check --device /dev/sdb >/dev/null 2>&1 || rc=$?
  [ "$rc" -ne 0 ] && pass "no lsblk: exit $rc" || fail "no lsblk"
  rc=0; "$REAL_BIN" backup-init check >/dev/null 2>&1 || rc=$?
  [ "$rc" -ne 0 ] && pass "a bad command line is refused" || fail "bad command line"
fi

# hs backup init: /dev/sdb must be a block device for `[ -b ]`; the first block device of this machine stands in (the stand-in lsblk decides the verdict)
blockdev=""
for d in /dev/loop0 /dev/sda /dev/vda /dev/nvme0n1 /dev/sdb /dev/mmcblk0; do [ -b "$d" ] && { blockdev=$d; break; }; done
if [ -z "$blockdev" ]; then
  note "no block device on this machine: the end-to-end cases of hs backup init are skipped" 2>/dev/null || true
else
  [ -n "$REAL_BIN" ] || { pass "end to end with the real binary: not run here (HOBNIX_REAL_BIN is not set)"; }
  for c in $([ -n "$REAL_BIN" ] && echo "blank mounted-child zfs-member"); do
    cp "$FIX/$c.json" "$FIXTURE"; : > "$LOG"; : > "$MARK"
    HOBNIX_BIN="" PATH=$PATH_SOLO init "$blockdev" --dry-run; old=$OUT; old_rc=$RC
    : > "$LOG"
    HOBNIX_BIN=$REAL_BIN init "$blockdev" --dry-run
    if [ "$RC" -eq "$old_rc" ] && [ "$OUT" = "$old" ] && [ "$(erased)" = 0 ]; then pass "end to end ($c): same output with and without the binary, nothing erased"
    else fail "end to end ($c): old rc $old_rc '$old', new rc $RC '$OUT'"; fi
  done
  # check refuses: today's sentence, nothing erased, even with HS_BACKUP_YES
  cp "$FIX/blank.json" "$FIXTURE"; : > "$LOG"; : > "$MARK"
  FAKE_CHECK_OUT='refused\t/dev/sdb1 /dev/sdb2' HOBNIX_BIN=$BIN/hobnix HS_BACKUP_YES=1 init "$blockdev"
  if [ "$RC" -ne 0 ] && has 'Refusing: /dev/sdb1 /dev/sdb2 is mounted, swap, or part of a pool.' && [ "$(erased)" = 0 ] && [ "$(cat "$MARK")" = check ]; then pass "check refuses: the old sentence, a refusal is final (the old check does not run, nothing erased)"
  else fail "check refuses (rc $RC)"; echo "$OUT" | head -n 6; fi
  # check unusable: the old check runs and refuses by itself
  cp "$FIX/mounted-child.json" "$FIXTURE"
  for how in "FAKE_CHECK_RC=1" "FAKE_CHECK_OUT=whatever" "FAKE_CHECK_OUT=refused\\t"; do
    : > "$LOG"
    env "$how" HOBNIX_BIN=$BIN/hobnix HS_BACKUP_YES=1 bash "$SCRIPTS/backup.sh" init "$blockdev" > "$WORK/out" 2>&1 </dev/null && RC=0 || RC=$?
    if [ "$RC" -ne 0 ] && grep -q 'Refusing: /dev/sdb1 is mounted' "$WORK/out" && [ "$(erased)" = 0 ]; then pass "check unusable ($how): the old lsblk and jq check refuses"
    else fail "check unusable ($how) (rc $RC)"; head -n 5 "$WORK/out"; fi
  done
  # no hobnix at all: the old check
  HOBNIX_BIN="" PATH=$PATH_SOLO init "$blockdev" --dry-run
  [ "$RC" -ne 0 ] && has 'Refusing: /dev/sdb1 is mounted' && pass "no hobnix: the old check refuses" || fail "no hobnix (rc $RC)"
  # a free disk with a typed name that is wrong: nothing erased
  cp "$FIX/blank.json" "$FIXTURE"; : > "$LOG"
  RC=0; OUT=$(printf 'wrong\n' | HOBNIX_BIN=$BIN/hobnix bash "$SCRIPTS/backup.sh" init "$blockdev" 2>&1) || RC=$?
  [ "$(erased)" = 0 ] && pass "a wrong typed name erases nothing" || fail "wrong name erased (rc $RC)"
fi
finish

#!/usr/bin/env bash
# hs health, hs health ack (the list) and hs health list-acks read through the program, and through the script when it fails; ack, unack and
# resume are done by the program, and by the script when it fails. No root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_LANG=en HS_PLAIN=1 HS_CALLER=test
D=$WORK/scripts; mkdir -p "$D"; cp -r "$SCRIPTS/lib" "$D/"; cp "$SCRIPTS/health.sh" "$SCRIPTS/health-ack.sh" "$D/"
export HS_ACK_FILE=$WORK/ack
cat > "$D/health-check.sh" <<'FAKE'
case "$1" in
  --dry-run) printf 'The script sees a problem\n\n' ;;
  --list) printf 'script:id\tThe script sees a problem\t-\n' ;;
esac
FAKE
printf 'script:ack\t1\t-\tme\t-\n' > "$HS_ACK_FILE"
cat > "$WORK/hobnix" <<'FAKE'
#!/usr/bin/env bash
[ -z "${PROGRAM_FAILS:-}" ] || { echo "half a line"; exit 70; }
case "$*" in
  "health --dry-run") printf 'The program sees a problem\n\n' ;;
  "health --list") printf 'program:id\tThe program sees a problem\t-\n' ;;
  "health list-acks") printf 'program:ack\t1\t-\tme\t-\n' ;;
  *) exit 64 ;;
esac
FAKE
chmod +x "$WORK/hobnix"
export HOBNIX_BIN=$WORK/hobnix
H="bash $D/health.sh"; A="bash $D/health-ack.sh"

echo "-- the program answers"
check_out "hs health" "The program sees a problem" $H
check_out "hs health ack" "program:id" $A ack
check_out "hs health list-acks" "program:ack" $A list-acks

echo "-- a failing program: the script reads"
for c in "$H" "$A ack" "$A list-acks"; do
  out=$(PROGRAM_FAILS=1 $c 2>&1 || true)
  check_out "${c##*/}: the script" "[Ss]cript" echo "$out"
  if grep -q "half a line" <<<"$out"; then fail "${c##*/}: nothing of the failed program"; else pass "${c##*/}: nothing of the failed program"; fi
done

echo "-- what stays on the script"
check_out "next (the fallback of the sys row)" "The script sees a problem" $H next
check_out "a given health check is asked" "The script sees a problem" env HS_HEALTH_CHECK="$D/health-check.sh" $H
echo "-- the changes"
cat > "$WORK/hobnix" <<'FAKE'
#!/usr/bin/env bash
case "$*" in "health --list") printf 'a:b\tsomething\t-\n'; exit 0 ;; esac
printf '%s\n' "$*" >> "$HS_ACK_FILE.asked"
[ -z "${PROGRAM_FAILS:-}" ] || exit 70
FAKE
export HS_BULK_PAUSE=$WORK/paused HS_EVENT_NOROOT=1 HS_STATE_DB=$WORK/ev.db HS_ACTOR=tester
asked() { cat "$HS_ACK_FILE.asked" 2>/dev/null; rm -f "$HS_ACK_FILE.asked"; }
: > "$HS_ACK_FILE"
check "ack" $A ack script:id --for 7d --note "a note"
check_eq "the program was asked" "health start ack script:id --for 7d --note a note" "$(asked)"
check_eq "the script writes nothing of its own" "" "$(cat "$HS_ACK_FILE")"
check "ack with a failing program" env PROGRAM_FAILS=1 $A ack script:id
check_eq "the script wrote the row" "script:id" "$(cut -f1 "$HS_ACK_FILE")"
asked >/dev/null
check "unack" $A unack script:id
check_eq "the program was asked to take it back" "health start unack script:id" "$(asked)"
check "unack with a failing program" env PROGRAM_FAILS=1 $A unack script:id
check_eq "the script took it back" "" "$(cat "$HS_ACK_FILE")"
asked >/dev/null
printf 'keys=one,two\n' > "$HS_BULK_PAUSE"
check "resume" $A resume
check_eq "the program was asked to lift the pause" "health start resume" "$(asked)"
check "resume with a failing program" env PROGRAM_FAILS=1 $A resume
check_eq "the script acknowledged the causes" "one two" "$(cut -f1 "$HS_ACK_FILE" | tr '\n' ' ' | sed 's/ $//')"
if [ -e "$HS_BULK_PAUSE" ]; then fail "the script lifted the pause"; else pass "the script lifted the pause"; fi
asked >/dev/null
check "an unknown id is refused before the program" bash -c "! $A ack no:such"
check_eq "nothing was asked" "" "$(asked)"
finish

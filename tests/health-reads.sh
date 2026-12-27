#!/usr/bin/env bash
# hs health, hs health ack (the list) and hs health list-acks read through the program, and through the script when it fails. No root.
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
finish

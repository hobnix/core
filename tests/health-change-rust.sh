#!/usr/bin/env bash
# `hobnix health plan|start ack|unack|resume` (hobnix_core::ops::health) and `scripts/health-change.sh` (`hs sys health plan|start`, with its work in
# scripts/health-ack.sh) side by side: the same words, each side on a copy of the same state (the list of acknowledgements, the pause marker, the
# problems: three expiry entries and a locked storage). The contract is stdout, the exit code, the list of acknowledgements and the pause marker
# after a start, and the events (compared as a sorted set), byte for byte. The times in the list (now, and now plus --for) are masked: both sides
# read the clock when they run.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the usage text on stderr when the first word is neither plan nor start (both exit 1);
#   - --for and --note given twice (the script prints both in the command line of the plan, the program the last of each);
#   - --for and --note in the other order (the plan names them as the web interface gives them: --for, then --note);
#   - the plan and the start of the script leave the record of a list run (health-since, events health.new and health.resolved), the program's
#     plan and start do not (a plan only reads): the events of those two kinds are left out of the comparison;
#   - the reason of a start that fails on the write (the script prints the last line of health-ack.sh, a message of the shell tools);
#   - an actor with characters outside the allowed ones that are more than one byte long (the script replaces each byte).
# No lock on both sides (a decision of the orchestrator for 0.15): an acknowledgement written while the health check prunes the list can be lost.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, python3 or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_PYTHON HS_HEALTH_ACK HS_HEALTH_CHECK HS_JOB_ID HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL SUDO_USER
export HS_LANG=en HS_PLAIN=1 LC_ALL=C.UTF-8 TZ=UTC HS_CALLER=test HS_SCRIPTS=$SCRIPTS HS_ACTOR=tester HS_NOTIFY_NO_SUDO=1
export HS_HEALTH_STATE=$WORK/h.state HS_SELFTEST_STATE=$WORK/none HS_BACKUP_STATE=$WORK/backup.state HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp
export HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state
export HS_DISKS_ROOT=$WORK/disks HS_EXPIRY_TODAY=2027-01-15 HS_EVENT_NOROOT=1 HS_PYTHON=$WORK/fake-python
export HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=$WORK/none HS_CAPABILITIES_TSV_OVERLAY=$WORK/none HS_NOW=1800000000
: > "$WORK/caps"
printf '#!/usr/bin/env bash\n[ "${2:-}" = emit ] || exit 0\nshift 2\necho "$*" >> "%s/events.log"\n' "$WORK" > "$WORK/fake-python"
chmod +x "$WORK/fake-python"

side() {   # side <rs|sh>: the state folders of that side
  export HS_STATE_DIR=$WORK/$1/state HS_RUN_DIR=$WORK/$1/run HS_ACK_FILE=$WORK/$1/ack HS_SINCE_FILE=$WORK/$1/since
  export HS_BULK_PAUSE=$WORK/$1/paused HS_NOTIFY_CHANNELS_DIR=$WORK/$1/channels
}
problems() {   # the problems both sides see: three of expiry, and a locked storage
  for d in rs sh; do
    mkdir -p "$WORK/$d/state" "$WORK/$d/run" "$WORK/$d/channels"
    printf 'soon\t2027-02-10\t\ndue\t2027-01-18\t\nold\t2026-12-01\tpay\n' > "$WORK/$d/state/expiry"
    : > "$WORK/$d/run/storage-locked"
  done
}
fresh() {   # fresh [ack text] [pause text]: the same state on both sides
  rm -rf "${WORK:?}/rs" "${WORK:?}/sh"; problems
  for d in rs sh; do
    [ -z "${1+x}" ] || printf '%b' "$1" > "$WORK/$d/ack"
    [ -z "${2+x}" ] || printf '%b' "$2" > "$WORK/$d/paused"
  done
}
masked() {   # the list of acknowledgements with the clock masked (the time, and an end that is a time of the day)
  [ -f "$1" ] || { echo "(no list)"; return; }
  sed -E 's/^([^\t]*)\t[0-9]{10}\t/\1\tT\t/; s/^([^\t]*\t[^\t]*)\t[0-9]{10}\t/\1\tU\t/' "$1"
}
leftovers() {   # what a side left, as one text
  local d=$1
  echo "== acks"; masked "$WORK/$d/ack"
  echo "== paused"; { [ -e "$WORK/$d/paused" ] && cat "$WORK/$d/paused"; } || echo "(none)"
  echo "== events"; sed -E 's/"until":"[0-9]{10}"/"until":"U"/' "$WORK/events.$d" 2>/dev/null | grep -v '^health\.\(new\|resolved\) ' | sort || true
}
same() {   # same <what> <exit code> <words...>
  local what=$1 code=$2; shift 2
  rm -f "$WORK/events.log" "$WORK/events.rs" "$WORK/events.sh"
  side rs; "$bin" health "$@" </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err"; echo $? > "$WORK/rs.rc"
  mv "$WORK/events.log" "$WORK/events.rs" 2>/dev/null || true
  side sh; bash "$SCRIPTS/health-change.sh" "$@" </dev/null >"$WORK/sh.out" 2>/dev/null; echo $? > "$WORK/sh.rc"
  mv "$WORK/events.log" "$WORK/events.sh" 2>/dev/null || true
  if cmp -s "$WORK/sh.out" "$WORK/rs.out" && cmp -s "$WORK/sh.rc" "$WORK/rs.rc"; then pass "same: $what"
  else fail "differs: $what: sh rc $(cat "$WORK/sh.rc") $(cat -A "$WORK/sh.out" | tr '\n' ' ' | head -c 900) | rs rc $(cat "$WORK/rs.rc") $(cat -A "$WORK/rs.out" | tr '\n' ' ' | head -c 900) $(head -c 300 "$WORK/rs.err")"; fi
  check_eq "$what: exit code" "$code" "$(cat "$WORK/sh.rc")"
  leftovers rs > "$WORK/rs.left"; leftovers sh > "$WORK/sh.left"
  if cmp -s "$WORK/sh.left" "$WORK/rs.left"; then pass "same files and events: $what"
  else fail "files differ: $what: sh $(cat -A "$WORK/sh.left" | tr '\n' ' ' | head -c 700) | rs $(cat -A "$WORK/rs.left" | tr '\n' ' ' | head -c 700)"; fi
}

echo "-- the checks of the words"
fresh
same "no action" 1 plan
same "unknown action" 1 plan frob
same "resume with words" 1 plan resume now
same "resume while nothing is paused" 1 plan resume
same "ack without an id" 1 plan ack
same "unack without an id" 1 plan unack
same "ack: --for without a value" 1 plan ack expiry:soon:soon --for
same "ack: --for in a wrong shape" 1 plan ack expiry:soon:soon --for 7
same "ack: --for too long" 1 plan ack expiry:soon:soon --for 10000d
same "ack: --for empty" 1 plan ack expiry:soon:soon --for ""
same "ack: --note without a value" 1 plan ack expiry:soon:soon --note
same "ack: --note of 201 characters" 1 plan ack expiry:soon:soon --note "$(printf 'x%.0s' $(seq 201))"
same "ack: an unknown option" 1 plan ack expiry:soon:soon --frob
same "ack: a word too many" 1 plan ack expiry:soon:soon extra
same "unack: a word too many" 1 plan unack expiry:soon:soon extra
same "an id with a slash" 1 plan ack "a/b"
same "an id that starts with a colon" 1 plan ack ":x"
same "not an active problem" 1 plan ack nope:problem
same "unack: not an active problem" 1 plan unack nope:problem
same "unack: not acknowledged" 1 plan unack expiry:soon:soon

echo "-- the plans"
same "ack" 0 plan ack expiry:soon:soon
same "ack with a time and a note" 0 plan ack expiry:soon:soon --for 7d --note "the renewal is ordered"
same "ack a problem of the locked storage" 0 plan ack storage:locked
fresh "expiry:soon:soon\t1700000000\t-\tann\tnote\n" "auto=1\nkeys=a,b\n"
same "ack: acknowledged already" 1 plan ack expiry:soon:soon
same "unack" 0 plan unack expiry:soon:soon
same "unack: an active problem that is not acknowledged" 1 plan unack expiry:due:due
same "resume" 0 plan resume

echo "-- the starts: ack"
fresh
same "ack" 0 start ack expiry:soon:soon
same "ack: it is acknowledged now" 1 start ack expiry:soon:soon
same "ack with a time and a note" 0 start ack expiry:due:due --for 2d --note "wait for the post"
same "ack with a note that has a tab" 0 start ack expiry:old:expired --note $'a\tb'
same "ack with a time of zero: the script's work refuses" 1 start ack storage:locked --for 0d
same "ack with the longest allowed time" 0 start ack storage:locked --for 9999w
fresh "expiry:soon:soon\t1700000000\t1\told\twho\tn\n"
same "ack over an acknowledgement that ended" 0 start ack expiry:soon:soon --note again
echo "-- the starts: unack"
fresh "expiry:soon:soon\t1700000000\t-\tann\tn1\nother:key\t1700000000\t-\tbob\tn2\nexpiry:soon:soon\t1700000001\t-\tann\tn3\n"
same "unack: both rows of the key go" 0 start unack expiry:soon:soon
same "unack: it is not acknowledged now" 1 start unack expiry:soon:soon
echo "-- the starts: resume"
fresh "" "auto=1\nkeys=expiry:soon:soon,expiry:due:due,not-a-problem,,\nsince=5\n"
same "resume acknowledges the causes and lifts the pause" 0 start resume
same "resume: nothing is paused now" 1 start resume
fresh "" "auto=1\nsince=5\n"
same "resume: a pause without causes" 0 start resume
finish

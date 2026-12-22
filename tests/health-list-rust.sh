#!/usr/bin/env bash
# The list of the problems that Rust prints (hobnix_core::health::list_lines, `hobnix health list`) and `scripts/health-check.sh --list` side by
# side, over the same state: the problems come from the expiry file and a marker of locked storage; the acknowledgements, the file of the times and
# the file of the channels told are varied. The contract is the seven columns of each line, their order, byte for byte, and what a run leaves
# behind: the file of the times (health-since), the memory of the channels told (.told) and the events health.new and health.resolved. Each side
# works on a copy of the state of its own; a second run on each side must change nothing.
# Not compared, because the script does not do what it says or the row does not promise it:
#   - the order of the events health.resolved (the script walks a hash table; the events are compared as sets);
#   - a key that is empty in the file of the times (bash refuses the subscript);
#   - an end of an acknowledgement or a time that does not fit in 64 bits;
#   - a folder or file that this user cannot write (the test runs as root);
#   - text that is not UTF-8, and a problem text with a tab in it (the list is cut at it).
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnix binary (cargo build in rust/, or HOBNIX_BIN)"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"
unset HOBNIX_BIN HOBNIX_LOG HS_CALLER HS_UNIT HS_NOTIFY_URL HS_NOTIFY_URL_SECOND HS_HEARTBEAT_URL HS_NOTIFY_SECOND_MIN
export HS_LANG=en HS_PLAIN=1 LC_ALL=C TZ=UTC HS_NOW=1800000000 HS_CALLER=test HS_NOTIFY_NO_SUDO=1   # 2027-01-15 08:00:00 UTC
export HS_STATE_DIR=$WORK/state HS_RUN_DIR=$WORK/run HS_BACKUP_STATE=$WORK/backup.state HS_SELFTEST_STATE=$WORK/none HS_HEALTH_STATE=$WORK/h.state
export HS_REPO=$WORK/norepo HS_TEMP_ROOT=$WORK/temp HS_UPS_CONF=$WORK/none HS_MACHINE_FILE=$WORK/machine.toml
export HS_BULK_TYPE_FILE=$WORK/bulk-type HS_SCRUB_STATE=$WORK/scrub.state HS_DISKS_ROOT=$WORK/disks HS_EXPIRY_TODAY=2027-01-15
export HS_CAPABILITIES_FILE=$WORK/caps HS_CAPABILITIES_TSV=$WORK/none HS_CAPABILITIES_TSV_OVERLAY=$WORK/none HS_SCRIPTS=$SCRIPTS
# the events: a fake python that writes the arguments after `state-db.py emit` (the environment of the scripts is a list, so no variable names
# the side: the file is moved after each run)
export HS_EVENT_NOROOT=1 HS_PYTHON=$WORK/fake-python
printf '#!/usr/bin/env bash\n[ "${2:-}" = emit ] || exit 0\nshift 2\necho "$*" >> "%s/events.log"\n' "$WORK" > "$WORK/fake-python"
chmod +x "$WORK/fake-python"
NOW=$HS_NOW
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$WORK/temp" "$WORK/rs" "$WORK/sh"
: > "$HS_CAPABILITIES_FILE"

# each side has its own acknowledgements, file of the times and folder of the channels
use() {   # use <rs|sh>
  export HS_SIDE=$1 HS_ACK_FILE=$WORK/$1/ack HS_SINCE_FILE=$WORK/$1/since HS_NOTIFY_CHANNELS_DIR=$WORK/$1/channels
  mkdir -p "$HS_NOTIFY_CHANNELS_DIR"
}
reset() { for d in rs sh; do rm -rf "${WORK:?}/$d"; mkdir -p "$WORK/$d/channels"; done; }
put() {   # put <ack|since|told> <printf text>: the same state on both sides
  local d f
  for d in rs sh; do
    case "$1" in told) f=$WORK/$d/channels/.told ;; *) f=$WORK/$d/$1 ;; esac
    printf '%b' "$2" > "$f"
  done
}
problems() {   # the same four problems for each case: three of expiry and a locked storage
  printf 'soon\t2027-02-10\t\ndue\t2027-01-18\t\nold\t2026-12-01\tpay\n' > "$HS_STATE_DIR/expiry"
  : > "$HS_RUN_DIR/storage-locked"
}
files() {   # what a side left behind, as one text
  local d=$1 f
  for f in "$WORK/$d/since" "$WORK/$d/channels/.told"; do
    if [ -e "$f" ]; then echo "== $(basename "$f")"; cat "$f"; else echo "== $(basename "$f") missing"; fi
  done
  echo "== events"; sort "$WORK/events.$d" 2>/dev/null || true
}
same() {   # same <what>: the lists and the leftovers of the two sides are equal
  if cmp -s "$WORK/sh.out" "$WORK/rs.out"; then pass "same list: $1"
  else fail "list differs: $1: sh $(cat -A "$WORK/sh.out" | head -c 1200) | rs $(cat -A "$WORK/rs.out" | head -c 1200) $(head -c 300 "$WORK/rs.err")"; fi
  files rs > "$WORK/rs.files"; files sh > "$WORK/sh.files"
  if cmp -s "$WORK/sh.files" "$WORK/rs.files"; then pass "same files and events: $1"
  else fail "files differ: $1: sh $(cat -A "$WORK/sh.files" | tr '\n' ' ' | head -c 1500) | rs $(cat -A "$WORK/rs.files" | tr '\n' ' ' | head -c 1500)"; fi
}
run_sides() {
  rm -f "$WORK/events.log" "$WORK/events.rs" "$WORK/events.sh"
  use rs; "$bin" health --list </dev/null >"$WORK/rs.out" 2>"$WORK/rs.err" || true
  mv "$WORK/events.log" "$WORK/events.rs" 2>/dev/null || true
  use sh; bash "$SCRIPTS/health-check.sh" --list </dev/null >"$WORK/sh.out" 2>/dev/null || true
  mv "$WORK/events.log" "$WORK/events.sh" 2>/dev/null || true
}
list() {   # list <what> <lines>
  run_sides
  same "$1"
  check_eq "$1: lines" "$2" "$(wc -l < "$WORK/sh.out" | tr -d ' ')"
  # a second run on each side changes nothing more: no event, the same files
  local before; before=$(files sh)
  run_sides
  check_eq "$1: a second run (script) leaves the same files" "${before//$'\n'== events*/}" "$(files sh | sed '/^== events$/,$d')"
  same "$1, second run"
}

problems
echo "-- no state"
reset
list "no acknowledgement, no times, no channels told" 4
rm -f "$HS_STATE_DIR/expiry" "$HS_RUN_DIR/storage-locked"
reset
list "no problem" 0

echo "-- the acknowledgements"
problems
reset
put ack 'expiry:soon:soon\t1700000000\t-\tann\tfor the move\n'
list "acknowledged for good" 4
reset
put ack "expiry:soon:soon\t1700000000\t$((NOW + 100))\tann\t\nexpiry:due:due\t1700000000\t$((NOW - 1))\tbob\tn\n"
list "one still running, one ended" 4
reset
put ack "expiry:soon:soon\t1700000000\t$NOW\t\t\n"
list "ending exactly now, no one named" 4
reset
put ack 'expiry:soon:soon\t1700000000\n\texpiry:old:expired\t1\t-\twho\n\nstorage:locked\t5\tsoon\tme'
list "an old row with two columns, a leading tab, a last line without a newline" 4
reset
put ack 'expiry:soon:soon\t1700000000\t-\ta\nexpiry:soon:soon\t1700000000\t12345\tb\n'
list "a key twice: the last row counts" 4

echo "-- since and the channels told"
reset
put since 'expiry:soon:soon\t1799990000\nexpiry:due:due\tnot-a-time\nstorage:locked\t7\nstale:key\t5\nexpiry:old:expired\t1790000000'
list "times, one that is no number, one without a newline, a key that is gone" 4
reset
put since 'expiry:soon:soon\t1799990000\nexpiry:due:due\t1799990001\nstorage:locked\t7\nexpiry:old:expired\t9\n'
list "the same set of problems: no event, the times stay" 4
reset
put since 'gone:a\t1\ngone:b\t2\nexpiry:soon:soon\t1799990000\n'
list "two problems resolved, three new" 4
reset
put since ''
list "an empty file of the times: all are new" 4
reset
printf 'expiry:soon:soon\t1799990000\tntfy,mail\nexpiry:due:due\t1\t\nexpiry:old:expired\t2\tmatrix\nexpiry:old:expired\t3\tmail\nstorage:locked\t5\nstale:key\t9\tmail\n\tnokey\tx\n' > "$WORK/rs/channels/.told"
cp "$WORK/rs/channels/.told" "$WORK/sh/channels/.told"
list "channels told: an empty one, two rows, a short one, a gone one is forgotten, a row without a key goes" 5
reset
put ack 'expiry:soon:soon\t1700000000\t-\tann\n'
put since 'expiry:soon:soon\t1799000000\n'
put told 'expiry:soon:soon\t1799000000\tntfy\n'
list "all three on one problem" 4

echo "-- no problem"
rm -f "$HS_STATE_DIR/expiry" "$HS_RUN_DIR/storage-locked"
reset
put since 'expiry:soon:soon\t1799000000\nstorage:locked\t5\n'
put told 'expiry:soon:soon\t1799000000\tntfy\nstorage:locked\t1\tmail\n'
list "all problems resolved: the file of the times is emptied, the channels told are forgotten" 0
finish

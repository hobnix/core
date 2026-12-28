#!/usr/bin/env bash
# The core topics of the live state (#1267): the collector of hs-live (scripts/live-collect.py) and the one of hobnixd, one after the other on the
# same topic table and a state database of their own, leave the same documents: a good read, a failing one, a capability that is on and one that
# is off, and with locked storage the topics marked run and skip. `hs` is a stand-in. Extension topics: tests/live-ext-rust.sh.
# The binary: HOBNIXD_BIN, else rust/target/debug|release/hobnixd (cargo build in rust/). Without one, python3, off Linux, or with a SQLite that
# hobnixd does not write with, the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIXD_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIXD_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnixd" "$root/rust/target/release/hobnixd"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
[ -n "$bin" ] && [ -x "$bin" ] || { echo "  skip  no hobnixd binary (cargo build in rust/, or HOBNIXD_BIN)"; exit 77; }
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"

export HS_STATE_DIR=$WORK/st HS_STATE_DB=$WORK/st/state.db HS_RUN_DIR=$WORK/run HS_PACKAGES_DIR=$WORK/pk HS_CAPABILITIES_FILE=$WORK/caps
export HS_LIVE_TOPICS=$WORK/topics.tsv HS_LIVE_LOAD_FILE=$WORK/load.json HS_LOCKED_MARKER=$WORK/locked HS_LIVE_SOCK=$WORK/live.sock
export HS_JOBS_DIR=$WORK/jobs HS_DAEMON_SOCKET=$WORK/poke.sock HS_LIVE_WATCH=0.2
mkdir -p "$HS_STATE_DIR" "$HS_RUN_DIR" "$HS_JOBS_DIR" "$HS_PACKAGES_DIR"
echo demo >"$HS_CAPABILITIES_FILE"
# topic, words of `hs sys`, interval, while locked, capability, groups, needs
{
  printf 'good\tgood\t60\trun\t-\t-\t-\n'
  printf 'bad\tbad\t60\trun\t-\t-\t-\n'
  printf 'words\ttwo words\t60\tskip\t-\t-\t-\n'
  printf 'capon\tcapon\t60\tskip\tdemo\t-\t-\n'
  printf 'capoff\tcapoff\t60\trun\tabsent\t-\t-\n'
} >"$HS_LIVE_TOPICS"
# live-collect.py has no knob for the table: it reads the one beside itself, so it runs from a copy of scripts/ that holds this one
cp -r "$SCRIPTS" "$WORK/scripts"
cp "$HS_LIVE_TOPICS" "$WORK/scripts/lib/live-topics.tsv"
cat >"$WORK/hs" <<'HS'
#!/usr/bin/env bash
case "$*" in
  "sys good") printf 'a\t1\nb\t-\n' ;;
  "sys bad") echo "no such thing" >&2; exit 3 ;;
  "sys two words") printf 'x\ty z\n' ;;
  "sys capon") echo on ;;
  "sys capoff") echo off ;;
  *) exit 1 ;;
esac
HS
chmod +x "$WORK/hs"

rows() {   # the documents: topic, payload, rc, has a generation, error, ttl, src, has a time
  python3 - "$HS_STATE_DB" <<'PY' 2>/dev/null
import sqlite3, sys
c = sqlite3.connect(sys.argv[1], timeout=5)
for r in c.execute("SELECT topic, payload, rc, gen > 0, err, ttl, src, ms IS NULL FROM live ORDER BY topic"):
    print(repr(r))
PY
}
empty() {   # no documents left; the database itself stays (hobnixd does not make or migrate one, state-db.py does)
  python3 - "$HS_STATE_DB" <<'PY'
import os, sqlite3, sys
if os.path.exists(sys.argv[1]):
    c = sqlite3.connect(sys.argv[1], timeout=5)
    c.execute("DELETE FROM live")
    c.commit()
PY
}
collect() {   # collect <out file> <documents> <command...>: runs a collector on an empty table until that many documents are there
  local out=$1 want=$2 pid i; shift 2
  empty
  "$@" >"$out.log" 2>&1 &
  pid=$!
  for ((i = 0; i < 150; i++)); do
    [ "$(rows | wc -l)" -ge "$want" ] && break
    sleep 0.2
  done
  sleep 0.5   # a topic that must not be read has had its chance
  rows >"$out"
  kill "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
}
both() {   # both <name> <documents>
  collect "$WORK/$1.py" "$2" env HS_BIN="$WORK/hs" python3 "$WORK/scripts/live-collect.py"
  collect "$WORK/$1.rs" "$2" env HS_DAEMON_LIVE_COLLECT=1 HS_DAEMON_UNIT_WATCH=0 HS_DAEMON_EVENT_NOTIFY=0 HS_SCRIPTS="$SCRIPTS" HS_WEB_HS="$WORK/hs" "$bin"
  if grep -q 'WAL-reset bug' "$WORK/$1.rs.log"; then echo "  skip  hobnixd does not write with this SQLite"; exit 77; fi
  check "$1: hs-live leaves $2 documents" test "$(wc -l <"$WORK/$1.py")" -eq "$2"
  if cmp -s "$WORK/$1.py" "$WORK/$1.rs"; then pass "$1: hobnixd leaves the same documents"
  else fail "$1: documents differ: hs-live: $(tr '\n' ' ' <"$WORK/$1.py")| hobnixd: $(tr '\n' ' ' <"$WORK/$1.rs")| log: $(tail -n 5 "$WORK/$1.rs.log" | tr '\n' ' ')"; fi
}

both unlocked 4
: >"$HS_LOCKED_MARKER"
both locked 2

finish

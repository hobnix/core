#!/usr/bin/env bash
# `hs sys live` (#1267): scripts/live_state.py and `hobnix live` read the same state database and print the same lines with the same exit code.
# The binary: HOBNIX_BIN, else rust/target/debug|release/hobnix (cargo build in rust/). Without one, python3 or off Linux the test is skipped (77).
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${HOBNIX_BIN:-}
if [ -z "$bin" ]; then
  [ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL) or HOBNIX_BIN"; exit 77; }
  for c in "$root/rust/target/debug/hobnix" "$root/rust/target/release/hobnix"; do [ -x "$c" ] && { bin=$c; break; }; done
fi
if [ -z "$bin" ] || ! "$bin" live probe </dev/null >/dev/null 2>&1; then
  echo "  skip  no hobnix binary with 'live' (cargo build in rust/, or HOBNIX_BIN)"; exit 77
fi
command -v python3 >/dev/null 2>&1 || { echo "  skip  needs python3"; exit 77; }
# shellcheck source=tests/lib.sh
. "$root/tests/lib.sh"

export HS_STATE_DIR=$WORK/st HS_STATE_DB=$WORK/st/state.db HS_PACKAGES_DIR=$WORK/pk HS_CAPABILITIES_FILE=$WORK/caps
export HS_LIVE_LIMITS=$WORK/limits.tsv
# both read the table next to the scripts: a copy of the folder with a table of the test
cp -r "$SCRIPTS" "$WORK/scripts"
SCRIPTS=$WORK/scripts
mkdir -p "$HS_STATE_DIR" "$HS_PACKAGES_DIR"
echo gateway >"$HS_CAPABILITIES_FILE"
printf 'note\t10\n' >"$HS_LIVE_LIMITS"
{
  printf 'status\tmonitor status\t5\n'
  printf 'pools\tpool list\t30\tskip\tgateway\tdisks,pools\tstatus\n'
  printf 'off\toff list\t30\trun\tnot-there\t-\t-\t90\n'
  printf 'never\tnever list\t10\n'
  printf 'idle\tidle list\t5\trun\t-\t-\t-\t-\tidle:60\n'
  printf 'empty\tempty list\t10\n'
} >"$SCRIPTS/lib/live-topics.tsv"

both() {   # both <name> <word...>: python and rust, output and exit code; tried again when a second passed between the two
  local name=$1; shift
  for _ in 1 2 3; do
    python3 "$SCRIPTS/live_state.py" "$@" >"$WORK/py" 2>"$WORK/py.err"; echo "rc $?" >>"$WORK/py"
    HS_SCRIPTS=$SCRIPTS "$bin" live "$@" >"$WORK/rs" 2>"$WORK/rs.err"; echo "rc $?" >>"$WORK/rs"
    cmp -s "$WORK/py" "$WORK/rs" && break
    sleep 0.3
  done
  if cmp -s "$WORK/py" "$WORK/rs"; then pass "$name"; else fail "$name: $(diff "$WORK/py" "$WORK/rs" | head -n 6 | tr '\n' ' ') $(head -c 300 "$WORK/rs.err")"; fi
}
all() {   # all <state name>
  both "$1: status" status
  both "$1: inspect" inspect
  both "$1: check" check
  both "$1: raw" raw status
}

all "no database"
python3 "$SCRIPTS/state-db.py" topic-bump --all >/dev/null 2>&1
all "no live tables"
seed() {   # seed <age of the heartbeat in seconds, - = none>
  python3 - "$SCRIPTS/state-db.py" "$1" <<'PY'
import importlib.util, sys, time
spec = importlib.util.spec_from_file_location("state_db", sys.argv[1])
db = importlib.util.module_from_spec(spec)
spec.loader.exec_module(db)
c = db.live_open()
now = int(time.time())
for t in ("live", "heartbeat", "live_delay", "demand"):
    c.execute("DELETE FROM %s" % t)
def doc(topic, out, updated, rc=0, gen=1, err=None, ts_err=None, ttl=None, src=None):
    c.execute("INSERT INTO live (topic, payload, updated, rc, gen, err, ts_err, ttl, src) VALUES (?,?,?,?,?,?,?,?,?)",
              (topic, out, updated, rc, gen, err, ts_err, ttl, src))
doc("status", "a\t1\nü \"q\"\n" + "x" * 65530 + "äöü", now - 1000, gen=7, src="monitor status")
doc("pools", "p\n", now - 500, rc=3, err="failed\there\n\x1b[1mü", ts_err=now - 400, ttl=2000)
doc("off", "", now - 5000)
doc("never", "", 0, rc=1, err="no such thing " + "y" * 300, ts_err=now - 100)
doc("idle", "i\n", now - 150)
if sys.argv[2] != "-":
    c.execute("INSERT INTO heartbeat (name, time, every, started) VALUES ('hs-live', ?, 5, ?)", (now - int(sys.argv[2]), now - 9999))
c.execute("INSERT INTO live_delay (topic, ms_last, ms_worst, ms_n, ms_recent, web_last, web_worst, web_n, web_recent) VALUES "
          "('status', 40, 12500, 3, '40,12500,7', 60, 90, 2, '60,90'), ('pools', NULL, NULL, 0, NULL, 15000, 15000, 1, '15000'), "
          "('gone', 1, 99999, 1, '99999', NULL, NULL, 0, NULL)")
c.execute("INSERT INTO demand VALUES ('idle', ?), ('old', ?)", (now + 500, now - 5))
c.commit()
PY
}
seed 1
all "collector running"
both "raw: a cut document" raw status
both "raw: a failed read" raw pools
both "raw: nothing stored" raw empty
both "raw: unknown topic" raw nothing
both "raw: no name" raw
mkdir -p "$HS_PACKAGES_DIR/demo"
echo demo >>"$HS_CAPABILITIES_FILE"
{
  printf 'name = "demo"\ntitle = "t"\nextension = true\n'
  printf '[[web.reads]]\nwords = "list"\nkind = "tsv"\nttl = 10\nlive = 10\n'
} >"$HS_PACKAGES_DIR/demo/capability.toml"
printf 'sys\tsys ext demo list\tx.sh\t-\th\t-\n' >"$HS_PACKAGES_DIR/demo/commands.tsv"
all "with an extension read"
both "raw: an extension read" raw ext-demo-list
check "the extension read is one of the topics" grep -q '"topic": "ext-demo-list"' "$WORK/rs"

topics_table() { python3 -c 'import sqlite3, sys; print(sorted(sqlite3.connect(sys.argv[1]).execute("SELECT * FROM topics").description and [r[:2] for r in sqlite3.connect(sys.argv[1]).execute("SELECT * FROM topics ORDER BY 1")]))' "$HS_STATE_DB"; }
before=$(topics_table)
HS_SCRIPTS=$SCRIPTS "$bin" live refresh status pools
check "refresh: exit 0" test $? -eq 0
check "refresh: the topics were counted up" test "$(topics_table)" != "$before"
seed 600
all "collector stopped"
seed -
all "no heartbeat"
echo "not a database, just some text that is long enough to be read" >"$HS_STATE_DB"
rm -f "$HS_STATE_DB-wal" "$HS_STATE_DB-shm"
both "broken file: status exit code" status
both "broken file: check" check

finish

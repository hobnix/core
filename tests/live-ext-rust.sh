#!/usr/bin/env bash
# The live reads and snapshots of extension packages (#1267): the collector of hs-live (scripts/live-collect.py) and the one of hobnixd, one after
# the other on the same package and state database, leave the same documents. `hs` is a stand-in; the package declaration is real.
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
mkdir -p "$HS_STATE_DIR/ext-snapshots/demo" "$HS_RUN_DIR" "$HS_JOBS_DIR" "$HS_PACKAGES_DIR/demo"
: >"$HS_LIVE_TOPICS"
echo demo >"$HS_CAPABILITIES_FILE"
{
  printf 'name = "demo"\ntitle = "t"\nextension = true\n'
  printf '[[web.reads]]\nwords = "list"\nkind = "tsv"\nttl = 10\nlive = 10\n'
  printf '[[web.reads]]\nwords = "bad"\nkind = "tsv"\nttl = 10\nlive = 10\n'
} >"$HS_PACKAGES_DIR/demo/capability.toml"
printf 'sys\tsys ext demo %s\tx.sh\t-\th\t-\n' list bad >"$HS_PACKAGES_DIR/demo/commands.tsv"
echo '{"ready":true}' >"$HS_STATE_DIR/ext-snapshots/demo/state.json"
cat >"$WORK/hs" <<'HS'
#!/usr/bin/env bash
case "$*" in
  "sys ext demo list") printf 'a\t1\n' ;;
  "sys ext demo bad") echo "no such thing" >&2; exit 3 ;;
  *) exit 1 ;;
esac
HS
chmod +x "$WORK/hs"

rows() {   # the three documents: topic, payload, rc, has a generation, error, ttl, src, has a time
  python3 - "$HS_STATE_DB" <<'PY' 2>/dev/null
import sqlite3, sys
c = sqlite3.connect(sys.argv[1], timeout=5)
for r in c.execute("SELECT topic, payload, rc, gen > 0, err, ttl, src, ms IS NULL FROM live WHERE topic LIKE 'ext-%' ORDER BY topic"):
    print(repr(r))
PY
}
collect() {   # collect <out file> <command...>: runs a collector until the three documents are there
  local out=$1 pid i; shift
  "$@" >"$out.log" 2>&1 &
  pid=$!
  for ((i = 0; i < 150; i++)); do
    [ "$(rows | wc -l)" -ge 3 ] && break
    sleep 0.2
  done
  rows >"$out"
  kill "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
}

collect "$WORK/py" env HS_BIN="$WORK/hs" python3 "$SCRIPTS/live-collect.py"
check "hs-live: the two reads and the snapshot are documents" test "$(wc -l <"$WORK/py")" -eq 3
python3 - "$HS_STATE_DB" <<'PY'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
c.execute("DELETE FROM live")
c.commit()
PY
collect "$WORK/rs" env HS_DAEMON_LIVE_COLLECT=1 HS_DAEMON_UNIT_WATCH=0 HS_DAEMON_EVENT_NOTIFY=0 HS_SCRIPTS="$SCRIPTS" HS_WEB_HS="$WORK/hs" "$bin"
if grep -q 'WAL-reset bug' "$WORK/rs.log"; then echo "  skip  hobnixd does not write with this SQLite"; exit 77; fi
if cmp -s "$WORK/py" "$WORK/rs"; then pass "hobnixd leaves the same documents"; else fail "documents differ: hs-live: $(tr '\n' ' ' <"$WORK/py")| hobnixd: $(tr '\n' ' ' <"$WORK/rs")| log: $(tail -n 5 "$WORK/rs.log" | tr '\n' ' ')"; fi

finish

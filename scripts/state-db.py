#!/usr/bin/env python3
"""The state database: /var/lib/hs/state.db, SQLite, WAL.

ONE writer (this program, started as root by scripts/state.sh), any number of read-only readers.
Reads open the file with mode=ro and query_only. A value that cannot be read is NULL / "unknown", never a stale number.

Commands (machine readable output; scripts/state.sh makes the pretty version for people):
  collect [--event]          read the disks (monitor.sh --disks + lsblk) and update disks / events / smart
  disks                      inventory, tab separated: serial model size dev state role pool first_seen last_seen worse note
  events [N]                 time kind subject text (newest last)
  emit <source>.<kind> <subject> [text] [--level info|warn|error] [--payload JSON]
                             the ONE writer of the event log (root; scripts/lib/event.sh, hs event emit); docs/adr/0005-events.md
  event-list [N] [--source S] [--after ID] [--before ID]  id time source kind subject level text payload (newest last; `-` for an empty field)
  event-kinds [--package P]  kind level payload keys meaning origin: the core kinds, then the kinds installed packages declare (origin core or the package; hs event kinds)
  audit-list [N]            id time actor result exit command (the audit.* events, newest last; hs audit, hs sys audit)
  disk-events [N]            local time TAB plugged in|taken out TAB text (newest last); the old file disk-events is imported once
  smart <serial|dev>         the stored SMART readings of one disk
  problems                   key TAB text for health-check.sh (missing disks, worsening disks, a collector that stopped)
  deck-disks                 the 5 fields per disk the status document uses (name bytes kind role temp), from the last reading
  inventory-json             {"known":N,"missing":[...],"worse":[...]} for the status document
  forget <serial|dev> [--yes]  remove a MISSING disk from the list for good
  read-put <key> [--ms N] [--rc N]  keep the output of a read (stdin): the table `reads`; nothing writes it since ADR 0026 (the live topics replaced it), kept for old callers
  rollup-add <kind> <user> [--n N] [--sum S] [--time T]  (numbers of 0 or more, a fraction is rounded: the columns are whole numbers) add to the monthly rollup of (month, user, kind): the table `rollups` (#927; docs/extensions-sdk.md)
  rollups [kind] [user]      month TAB user TAB kind TAB n TAB sum, oldest month first
  usage-record <key> <used> <size>  one reading of a pool / filesystem fill level (bytes; backup: percent and 100), at most one per hour and key
  usage <key> [days]         the readings of the last N days (default 60): time TAB used TAB size, oldest first (scripts/forecast.py reads them)
  read-get <key>             the kept output (nothing and exit 1 when there is none)
  demand-put <topic>...      lease the topics the open pages of the web server want (D14, table `demand`, 30 s); `*` = every topic (hobnixd calls it)
  live-sample <topic> <ms>            a browser sample of the delay of a live topic (#486; the web interface calls it)
  topic-bump <topic|event:kind|kind:name|@group|--all>...  count one change up in the table `topics` (docs/adr/0005-events.md rule 5): live_refresh and the collector call it
  read-fail <key> --err TEXT [--ms N] [--rc N]  a run with no output: keeps the old output, records err and ts_err (#324)
  reads                      key TAB age in seconds (-1 = never read well) TAB milliseconds TAB exit code TAB bytes TAB status TAB gen TAB err TAB err age, oldest first
  live_open, live_load, live_put, live_fail, live_delete, live_beat: in-process only, used by live-collect.py
                             (ADR 0026): the tables `live` and `heartbeat`; no command line
  baseline-run               the daily SMART check: read every disk through disk-health.sh --readings, compare with the stored reading,
                             update the table baseline (docs/PLAN-disk-health.md)
  baseline                   machine line per disk: serial dev kind level since last_read first_read wwn realloc pending uncorr crc
                             nv_crit nv_media nv_used nv_spare present note
Environment (tests): HS_STATE_DB, HS_STATE_DIR, HS_MONITOR (command), HS_LSBLK, HS_LOCKED_MARKER, HS_NOW,
HS_STATE_SMART_EVERY (seconds, default 900), HS_STATE_WORSE_DAYS (default 14), HS_DISK_HEALTH (the reading command),
HS_SMART_FAIL_REALLOC (10), HS_SMART_FAIL_MEDIA (10), HS_SMART_WEAR_JUMP (3), HS_SMART_HOLD_DAYS (7), HS_SMART_WAKE_DAYS (6),
HS_SMART_STALE (seconds, default 2*86400+3600),
HS_EVENT_KEEP (rows kept in the event log, default 5000), HS_EVENT_DAYS (age limit in days, default 90),
HS_EVENT_EPHEMERAL_DAYS (pkg events of the class ephemeral, default 7), HS_EVENT_METRIC_DAYS (class metric, default 35; keep a monthly rollup instead).
"""
import json
import os
import re
import socket
import sqlite3
import subprocess
import sys
import time

STATE_DIR = os.environ.get("HS_STATE_DIR", "/var/lib/hs")
DB = os.environ.get("HS_STATE_DB", os.path.join(STATE_DIR, "state.db"))
HERE = os.path.dirname(os.path.abspath(__file__))
SMART_EVERY = int(os.environ.get("HS_STATE_SMART_EVERY", "900"))
WORSE_DAYS = int(os.environ.get("HS_STATE_WORSE_DAYS", "14"))
STALE_S = int(os.environ.get("HS_STATE_STALE", "1800"))
KEEP_EVENTS = int(os.environ.get("HS_EVENT_KEEP", "5000"))
EVENT_DAYS = int(os.environ.get("HS_EVENT_DAYS", "90"))
EPHEMERAL_DAYS = int(os.environ.get("HS_EVENT_EPHEMERAL_DAYS", "7"))
METRIC_DAYS = int(os.environ.get("HS_EVENT_METRIC_DAYS", "35"))
WARN_KINDS = ("worse", "missing")
SMART_KEEP_DAYS = 400
SMART_THIN_DAYS = 30
# the daily SMART check (baseline): thresholds in one place
FAIL_REALLOC = int(os.environ.get("HS_SMART_FAIL_REALLOC", "10"))
FAIL_MEDIA = int(os.environ.get("HS_SMART_FAIL_MEDIA", "10"))
WEAR_JUMP = int(os.environ.get("HS_SMART_WEAR_JUMP", "3"))
HOLD_DAYS = int(os.environ.get("HS_SMART_HOLD_DAYS", "7"))
WAKE_DAYS = int(os.environ.get("HS_SMART_WAKE_DAYS", "6"))
BASELINE_STALE_S = int(os.environ.get("HS_SMART_STALE", str(2 * 86400 + 3600)))


def now():
    return int(os.environ.get("HS_NOW") or time.time())


def live_sock_path():
    return os.environ.get("HS_LIVE_SOCK") or os.path.join(os.environ.get("HS_RUN_DIR") or "/run/hs", "live.sock")


def poke():
    """ADR 0026 decision 9 (D11): one datagram to the web server, "look at the counters now", sent after the commit of a counter bump. It carries no
    data. It never blocks and never fails the write: non-blocking, every error ignored (no socket, nobody listening, a full queue). Returns True when
    the datagram was handed over (tests). The 1 s watcher of web-serve.py stays the fallback."""
    s = None
    try:
        s = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
        s.setblocking(False)
        s.sendto(b"1", live_sock_path())
        return True
    except Exception:           # also AttributeError on a platform without unix sockets
        return False
    finally:
        if s is not None:
            try:
                s.close()
            except Exception:
                pass


# the commands that count a topic up or write an event-log row (topic-bump pokes itself, only when it counted): after one of them the web server is poked (never after a read)
POKE_CMDS = ("read-put", "emit", "collect", "forget")


SCHEMA = """
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE IF NOT EXISTS disks (
  serial TEXT PRIMARY KEY, model TEXT, size INTEGER, dev TEXT,
  first_seen INTEGER, last_seen INTEGER, role TEXT, pool TEXT,
  state TEXT NOT NULL DEFAULT 'ok', note TEXT, worse INTEGER NOT NULL DEFAULT 0,
  temp INTEGER, kind TEXT);
CREATE TABLE IF NOT EXISTS events (
  id INTEGER PRIMARY KEY AUTOINCREMENT, time INTEGER NOT NULL, kind TEXT NOT NULL, subject TEXT, text TEXT,
  source TEXT NOT NULL DEFAULT 'storage', level TEXT NOT NULL DEFAULT 'info', payload TEXT, v INTEGER NOT NULL DEFAULT 1);
CREATE TABLE IF NOT EXISTS smart (
  time INTEGER NOT NULL, serial TEXT NOT NULL, realloc INTEGER, pending INTEGER, crc INTEGER, temp INTEGER, hours INTEGER);
CREATE INDEX IF NOT EXISTS smart_serial ON smart (serial, time);
-- the daily SMART check: the last reading per disk (key: serial) and the level it earned from what changed since the reading before
CREATE TABLE IF NOT EXISTS baseline (serial TEXT PRIMARY KEY, wwn TEXT, dev TEXT, kind TEXT, first_read INTEGER, last_read INTEGER, last_try INTEGER, hours INTEGER, realloc INTEGER, pending INTEGER, uncorr INTEGER, crc INTEGER, nv_crit INTEGER, nv_media INTEGER, nv_used INTEGER, nv_spare INTEGER, nv_spare_thr INTEGER, level TEXT NOT NULL DEFAULT 'healthy', level_time INTEGER, note TEXT);
CREATE TABLE IF NOT EXISTS samples (
  time INTEGER NOT NULL, cpu INTEGER, mem INTEGER, gpu INTEGER, rx INTEGER, tx INTEGER, boot INTEGER NOT NULL DEFAULT 0);
-- the output of the slow `hs sys ...` reads, written by nobody since ADR 0026 (the live topics took the reads over); `hs sys state reads` still shows it
CREATE TABLE IF NOT EXISTS topics (topic TEXT PRIMARY KEY, gen INTEGER NOT NULL DEFAULT 0, time INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS reads (
  key TEXT PRIMARY KEY, payload TEXT NOT NULL, updated INTEGER NOT NULL, ms INTEGER, rc INTEGER NOT NULL DEFAULT 0,
  gen INTEGER NOT NULL DEFAULT 0, err TEXT, ts_err INTEGER, ttl INTEGER);
-- fill levels for the capacity forecast (scripts/forecast.py, health-check.sh): one reading per hour and key
CREATE TABLE IF NOT EXISTS usage (
  time INTEGER NOT NULL, key TEXT NOT NULL, used INTEGER NOT NULL, size INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS usage_key ON usage (key, time);
-- monthly rollups for extensions (#927): one row per (month, user, kind) instead of raw ticks; never pruned, a few rows per user and month
CREATE TABLE IF NOT EXISTS rollups (
  month TEXT NOT NULL, user TEXT NOT NULL, kind TEXT NOT NULL, n INTEGER NOT NULL DEFAULT 0, sum INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (month, user, kind));
CREATE TABLE IF NOT EXISTS hours (
  hour INTEGER PRIMARY KEY, cpu REAL, mem REAL, gpu REAL, rx REAL, tx REAL, up REAL, boot INTEGER NOT NULL DEFAULT 0);
"""


class SchemaTooNew(Exception):
    pass


def schema_steps():
    """The migrations, in order: (version it leads to, oldest writer afterwards, function). A step must be safe to run twice (check first, change
    inside BEGIN IMMEDIATE), because two writers may start at once and a crash can leave the version behind. A new schema change: add a step here
    (SCHEMA_VERSION follows), and never edit an old step. Version 2 is the first numbered one: the columns of `events` and `reads` (#324) were
    added by the two functions before the number existed, so an old database of any age lands on 2.

    The oldest writer (#1352) is the lowest schema version whose programs may still write the database after the step; it keeps events and live
    updates working after a rollback. KEEP the number of the step before only if every writer from that version on stays correct without knowing
    the change. Examples: a new table it never has to fill; a new column that may be NULL or has a DEFAULT, in a table whose rows every older
    writer inserts with the column names; a new index that is not unique.
    RAISE it to the step's own version in every other case, and when in doubt. Examples: a table or column removed or renamed (the schema script
    of an older writer would make a removed table again); a new type or meaning of a column or value; ANY new column in `meta`, `smart`, `hours`,
    `samples` or `usage`, whose rows are inserted without column names; a new column an older INSERT OR REPLACE would reset although it must keep
    its value; a new NOT NULL without DEFAULT, unique or check constraint or trigger; data that moved elsewhere, or that must change together
    with other data. The number never goes down. The Rust writer of #1336 follows the same rule."""
    return ((2, 2, lambda c: (migrate_events(c), migrate_reads(c))),)


SCHEMA_VERSION = schema_steps()[-1][0]
OLDEST_WRITER_KEY = "oldest_writer"        # a row of `meta`: part of the contract with later releases, never renamed


def oldest_writer(c):
    """The oldest schema version that may still write this database, None when it does not say (a release before #1352 wrote it)."""
    if not c.execute("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta'").fetchone():
        return None
    row = c.execute("SELECT value FROM meta WHERE key = ?", (OLDEST_WRITER_KEY,)).fetchone()
    return int(row[0]) if row and re.fullmatch(r"[0-9]{1,9}", str(row[0])) else None


def refuse_below_oldest_writer(c):
    """Raise SchemaTooNew when the database names an oldest writer above this program. Returns the number, or None. Reads only."""
    oldest = oldest_writer(c)
    if oldest is not None and SCHEMA_VERSION < oldest:
        raise SchemaTooNew("state.db may be written from schema version %d on, this release knows up to %d: it was written by a newer release"
                           % (oldest, SCHEMA_VERSION))
    return oldest


def check_may_write(c):
    """The schema version of the database, or SchemaTooNew when this program must not write it. A newer database is refused unless it says that
    this version may still write it: an old script must not write into a layout it does not know. Reads only."""
    oldest = refuse_below_oldest_writer(c)
    have = c.execute("PRAGMA user_version").fetchone()[0]
    if oldest is None and have > SCHEMA_VERSION:
        raise SchemaTooNew("state.db has schema version %d, this release knows up to %d: it was written by a newer release" % (have, SCHEMA_VERSION))
    return have


def raise_oldest_writer(c, version):
    """Store the oldest writer. It only goes up, also when another writer stores a higher one at the same moment; writes nothing when it is there."""
    stored = oldest_writer(c)
    if stored is not None and stored >= version:
        return
    with c:
        c.execute("INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value "
                  "WHERE CAST(meta.value AS INTEGER) < CAST(excluded.value AS INTEGER)", (OLDEST_WRITER_KEY, str(version)))


def migrate_schema(c):
    """Bring the database to SCHEMA_VERSION (PRAGMA user_version) and store its oldest writer. A newer database that this program may still
    write is left as it is. user_version 0 is a database from before the number existed."""
    have = check_may_write(c)
    if have > SCHEMA_VERSION:
        return
    for version, oldest, fn in schema_steps():
        if version > have:
            raise_oldest_writer(c, oldest)     # before the change: an older writer is locked out no later than the layout changes
            fn(c)
            c.execute("PRAGMA user_version=%d" % version)
    raise_oldest_writer(c, schema_steps()[-1][1])


def open_rw(threads=False):
    os.makedirs(os.path.dirname(DB) or ".", exist_ok=True)
    c = sqlite3.connect(DB, timeout=30, check_same_thread=not threads)
    c.execute("PRAGMA busy_timeout=30000")      # several writers (hs-live, hooks, hs state): wait for the lock, never fail at once
    check_may_write(c)                          # before the first write: the schema script would make a table a newer release removed
    c.execute("PRAGMA journal_mode=WAL")
    c.execute("PRAGMA synchronous=NORMAL")
    c.executescript(SCHEMA)
    migrate_schema(c)
    import_disk_events(c)
    return c


DISK_EVENT_KINDS = {"plugged in": "plugged", "taken out": "removed"}


def import_disk_events(c):
    """One time: the lines of the old file /var/lib/hs/disk-events (time TAB label TAB text, local time) become rows of the event log
    (source disk, kind plugged | removed | other). The file is renamed to disk-events.imported, not deleted. Rows that exist already are
    skipped, so a crash between the commit and the rename imports nothing twice."""
    src = os.path.join(STATE_DIR, "disk-events")
    if not os.path.isfile(src) or events_target() != "state":      # the old file waits until the log is in state.db again
        return
    try:
        with open(src, encoding="utf-8", errors="replace") as f:
            lines = f.read().splitlines()
    except OSError:
        return
    with c:
        for line in lines:
            f = line.split("	", 2)
            if len(f) < 2:
                continue
            try:
                t = int(time.mktime(time.strptime(f[0].strip(), "%Y-%m-%d %H:%M")))
            except ValueError:
                continue
            kind = DISK_EVENT_KINDS.get(f[1].strip(), "other")
            text = one_line(f[2] if len(f) > 2 else "")
            if kind == "other":
                text = one_line(f[1] + ": " + text)
            subject = text.split(",", 1)[0].split(":", 1)[0].strip()[:60]
            if c.execute("SELECT 1 FROM events WHERE source='disk' AND time=? AND kind=? AND text=?", (t, kind, text)).fetchone():
                continue
            event(c, t, kind, subject, text, "disk", kind_level("disk", kind))
    try:
        os.replace(src, src + ".imported")
    except OSError:
        pass


EVENT_COLS = (("source", "TEXT NOT NULL DEFAULT 'storage'"), ("level", "TEXT NOT NULL DEFAULT 'info'"),
              ("payload", "TEXT"), ("v", "INTEGER NOT NULL DEFAULT 1"))


READS_COLS = (("gen", "INTEGER NOT NULL DEFAULT 0"), ("err", "TEXT"), ("ts_err", "INTEGER"), ("ttl", "INTEGER"))


def migrate_reads(c):
    """Bring an old `reads` table to the live entry shape (gen, err, ts_err, ttl; docs/PLAN-web-cache.md "Reads table", #324). Same pattern as
    migrate_events: checked again inside BEGIN IMMEDIATE because two writers may start at once. Old rows keep payload, updated, ms and rc."""
    def missing():
        have = {r[1] for r in c.execute("PRAGMA table_info(reads)")}
        return [(col, decl) for col, decl in READS_COLS if col not in have]
    if not missing():
        return
    c.execute("BEGIN IMMEDIATE")
    try:
        for col, decl in missing():
            c.execute("ALTER TABLE reads ADD COLUMN %s %s" % (col, decl))
        c.commit()
    except sqlite3.Error:
        c.rollback()
        raise


def migrate_events(c):
    """Add the event log columns to an old table. Two writers may start at once: the check is made again inside BEGIN IMMEDIATE,
    and the transaction ends here, so no write lock stays open."""
    def missing():
        have = {r[1] for r in c.execute("PRAGMA table_info(events)")}
        return [(col, decl) for col, decl in EVENT_COLS if col not in have]
    if not missing():
        return
    c.execute("BEGIN IMMEDIATE")
    try:
        for col, decl in missing():
            c.execute("ALTER TABLE events ADD COLUMN %s %s" % (col, decl))
            if col == "level":      # old rows: the two kinds that are bad news
                c.execute("UPDATE events SET level='warn' WHERE kind IN (%s)" % ",".join("'%s'" % k for k in WARN_KINDS))
        c.commit()
    except sqlite3.Error:
        c.rollback()
        raise


def open_ro():
    """Read-only; None when the database does not exist yet (the readers then answer with nothing, never with an error)."""
    if not os.path.exists(DB):
        return None
    try:
        c = sqlite3.connect("file:%s?mode=ro" % DB.replace("\\", "/"), uri=True, timeout=10)
        c.execute("PRAGMA query_only=1")
        c.execute("SELECT 1 FROM disks LIMIT 1")
        return c
    except sqlite3.Error:
        return None


BASH = os.environ.get("HS_TEST_BASH", "bash")


def run(cmd, timeout=60):
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, stdin=subprocess.DEVNULL)
        return r.stdout if r.returncode == 0 else ""
    except (OSError, subprocess.SubprocessError):
        return ""


def num(s):
    s = (s or "").strip()
    return int(s) if re.fullmatch(r"\d+", s) else None


def fnum(s):
    """A finite number as int or float (not negative, no exponent), else None; for rollup-add --n/--sum."""
    s = (s or "").strip()
    if re.fullmatch(r"\d+", s):
        return int(s)
    return float(s) if re.fullmatch(r"\d+\.\d+", s) else None


def unescape(s):
    return re.sub(r"\\x([0-9a-fA-F]{2})", lambda m: chr(int(m.group(1), 16)), s)


def read_monitor():
    """name -> dict from monitor.sh --disks (name bytes kind role temp health hours realloc pending crc rest free)."""
    cmd = os.environ.get("HS_MONITOR")
    out = run([BASH, cmd or os.path.join(HERE, "monitor.sh"), "--disks"], 120)
    rows = {}
    for line in out.splitlines():
        f = line.split("\t")
        if len(f) < 10 or not f[0]:
            continue
        rows[f[0]] = {"name": f[0], "bytes": num(f[1]), "kind": f[2], "role": f[3], "temp": num(f[4]), "health": f[5],
                      "hours": num(f[6]), "realloc": num(f[7]), "pending": num(f[8]), "crc": num(f[9])}
    return rows


def read_identity():
    """name -> (serial, model) from lsblk raw output (spaces are escaped as \\x20, so the columns split cleanly)."""
    lsblk = os.environ.get("HS_LSBLK")
    out = run([BASH, lsblk, "-dnr", "-o", "NAME,SERIAL,MODEL"] if lsblk else ["lsblk", "-dnr", "-o", "NAME,SERIAL,MODEL"])
    ident = {}
    for line in out.splitlines():
        p = line.split(" ", 2)
        if not p or not p[0]:
            continue
        serial = unescape(p[1]).strip() if len(p) > 1 else ""
        model = unescape(p[2]).strip() if len(p) > 2 else ""
        ident[p[0]] = (serial, model)
    return ident


def pool_of(role):
    if not role or role in ("system", "free", "mounted", "backup disk", "unknown"):
        return ""
    if role.startswith("bulk "):
        return "bulk"
    return role


def _event_store():
    """The module that says where the event log is (scripts/lib/event_store.py, ADR 0042)."""
    global _EVENT_STORE
    if _EVENT_STORE is None:
        import importlib.util
        spec = importlib.util.spec_from_file_location("event_store", os.path.join(HERE, "lib", "event_store.py"))
        _EVENT_STORE = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(_EVENT_STORE)
    return _EVENT_STORE


_EVENT_STORE = None


def events_target():
    """`state`, `history`, or `invalid` for a setting historyStore that is neither (a line on stderr): the events must not go to a file by a
    guess, and a collector run goes on without them. The readers fall back to state.db and say nothing."""
    try:
        return _event_store().history_store()
    except ValueError as e:
        print("hs: %s: events are not written" % e, file=sys.stderr)
        return "invalid"


def event_class(source, kind):
    """The class stored with a row in history.db: for a core kind the one in lib/event-classes.tsv (`important`, `ephemeral`), for a package kind
    what its package declared (`ephemeral`, `metric`), else `normal`. The same rule as the Rust writer."""
    if source != "pkg":
        try:
            with open(os.path.join(HERE, "lib", "event-classes.tsv"), encoding="utf-8") as f:
                for line in f:
                    p = line.rstrip("\n").split("\t")
                    if len(p) >= 2 and p[0] == "%s.%s" % (source, kind) and p[1] in ("important", "ephemeral"):
                        return p[1]
        except OSError:
            pass
        return "normal"
    try:
        by = _pkg_events().kinds_by_retention()
    except Exception:
        return "normal"
    full = "pkg." + kind
    for cls in ("ephemeral", "metric"):
        if full in by.get(cls, []):
            return cls
    return "normal"


def event(c, t, kind, subject, text, source="storage", level=None, payload=None):
    """The one INSERT into the event log. payload: a JSON text (an object) or None. With historyStore = history the row goes to history.db
    (its own transaction, not that of `c`); True when it was written, False after a line on stderr (an event is best effort)."""
    if level is None:
        level = "warn" if kind in WARN_KINDS else "info"
    target = events_target()
    if target == "invalid":
        return False
    if target == "history":
        store = _event_store()
        try:
            store.write_event(t, kind, subject, text, source, level, payload, event_class(source, kind))
            return True
        except store.HistoryError as e:
            print("hs: event %s.%s not written: %s" % (source, kind, e), file=sys.stderr)
            return False
    c.execute("INSERT INTO events (time, kind, subject, text, source, level, payload) VALUES (?,?,?,?,?,?,?)",
              (t, kind, subject, text, source, level, payload))
    return True


def open_events_ro():
    """Read-only connection to the file that holds the event log; None when there is none yet (the readers then answer with nothing)."""
    store = _event_store()
    path = store.read_path()
    if path == DB:
        return open_ro()
    if not os.path.exists(path):
        return None
    try:
        c = sqlite3.connect("file:%s?mode=ro" % path.replace("\\", "/"), uri=True, timeout=10)
        c.execute("PRAGMA query_only=1")
        c.execute("SELECT 1 FROM events LIMIT 1")
        return c
    except sqlite3.Error:
        return None


def kind_level(source, kind):
    """The level a kind has in scripts/lib/event-kinds.tsv; for pkg.* kinds the level its package declares (scripts/lib/pkg_events.py);
    info for a kind that is not listed."""
    try:
        with open(os.path.join(HERE, "lib", "event-kinds.tsv"), encoding="utf-8") as f:
            for line in f:
                p = line.rstrip("\n").split("\t")
                if len(p) >= 2 and p[0] == "%s.%s" % (source, kind) and p[1] in ("info", "warn", "error"):
                    return p[1]
    except OSError:
        pass
    if source == "pkg":
        try:
            import importlib.util
            spec = importlib.util.spec_from_file_location("pkg_events", os.path.join(HERE, "lib", "pkg_events.py"))
            mod = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(mod)
            r = mod.find("pkg." + kind)
            if r:
                return r["level"]
        except Exception:
            pass
    return "info"


def cmd_event_kinds(args):
    """Core kinds (event-kinds.tsv) and the declared kinds of the packages (pkg_events.declarations()); tab separated, `-` = empty."""
    only = None
    if args[:1] == ["--package"] and len(args) == 2:
        only = args[1]
    elif args:
        print("usage: event-kinds [--package P]", file=sys.stderr)
        return 2
    rows = []
    if only is None:
        try:
            with open(os.path.join(HERE, "lib", "event-kinds.tsv"), encoding="utf-8") as f:
                for line in f:
                    p = line.rstrip("\n").split("\t")
                    if len(p) >= 4 and not line.startswith("#"):
                        rows.append([p[0], p[1], p[2], p[3], "core"])
        except OSError:
            pass
    import importlib.util
    spec = importlib.util.spec_from_file_location("pkg_events", os.path.join(HERE, "lib", "pkg_events.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    for name, recs in sorted(mod.declarations().items()):
        if only is None or only == name:
            rows += [[r["kind"], r["level"], r["payload"], r["meaning"], name] for r in recs]
    for r in rows:
        print("\t".join(x or "-" for x in r))
    return 0


def _pkg_events():
    import importlib.util
    spec = importlib.util.spec_from_file_location("pkg_events", os.path.join(HERE, "lib", "pkg_events.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def trim_events(c, t):
    """Retention in one place. General: the newest KEEP_EVENTS rows, nothing older than EVENT_DAYS (whichever removes more). Then by the
    class a package declared (#927): its `ephemeral` kinds go after EPHEMERAL_DAYS, its `metric` kinds after METRIC_DAYS (the extension keeps
    a rollup, see rollup_add); `audit` and kinds without a declaration only follow the general rule."""
    c.execute("DELETE FROM events WHERE id NOT IN (SELECT id FROM events ORDER BY id DESC LIMIT ?)", (KEEP_EVENTS,))
    c.execute("DELETE FROM events WHERE time < ?", (t - EVENT_DAYS * 86400,))
    if not c.execute("SELECT 1 FROM events WHERE source='pkg' LIMIT 1").fetchone():
        return
    try:
        by = _pkg_events().kinds_by_retention()
    except Exception:
        return
    for cls, days in (("ephemeral", EPHEMERAL_DAYS), ("metric", METRIC_DAYS)):
        for kind in by.get(cls, []):
            # the log stores source and kind apart: "pkg.x.y" is source "pkg", kind "x.y"
            c.execute("DELETE FROM events WHERE source='pkg' AND kind=? AND time < ?", (kind[len("pkg."):], t - days * 86400))


def rollup_add(c, t, user, kind, n=1, total=0):
    """Add to the monthly rollup of (month of t in UTC, user, kind): upsert, so a month is one row however many ticks it had."""
    month = time.strftime("%Y-%m", time.gmtime(t))
    c.execute("INSERT INTO rollups (month, user, kind, n, sum) VALUES (?,?,?,?,?) "
              "ON CONFLICT(month, user, kind) DO UPDATE SET n = n + excluded.n, sum = sum + excluded.sum",
              (month, user, kind, n, total))


def label(model, serial):
    return "%s%s" % (model or "disk", (" (S/N %s)" % serial) if serial and not serial.startswith("dev:") else "")


def collect(args):
    if os.environ.get("HS_STATE_NO_COLLECT"):     # tests of other scripts that call the collector
        return 0
    t = now()
    mon = read_monitor()
    ident = read_identity()
    locked = os.path.exists(os.environ.get("HS_LOCKED_MARKER", "/run/hs/storage-locked"))
    c = open_rw()
    with c:   # one transaction: a run that fails changes nothing
        if not mon or not ident:
            # the source failed: say so, change nothing else (a disk is never missing because a tool did not answer)
            c.execute("INSERT OR REPLACE INTO meta VALUES ('collect_ok','0')")
            c.execute("INSERT OR REPLACE INTO meta VALUES ('collect_try',?)", (str(t),))
            return 0
        seed = c.execute("SELECT COUNT(*) FROM disks").fetchone()[0] == 0
        seen = set()
        last_smart = {}
        for r in c.execute("SELECT serial, MAX(time) FROM smart GROUP BY serial"):
            last_smart[r[0]] = r[1]
        base_from = t - WORSE_DAYS * 86400
        for name, d in mon.items():
            serial, model = ident.get(name, ("", ""))
            tracked = bool(serial)
            key = serial if tracked else "dev:%s" % name
            seen.add(key)
            role = d["role"]
            row = c.execute("SELECT state, role, pool, worse FROM disks WHERE serial=?", (key,)).fetchone()
            if locked:
                # pool membership is not readable while the storage is locked: keep what we knew
                role, pool = (row[1], row[2]) if row else ("unknown", "")
            else:
                pool = pool_of(role)
            state = "ok" if tracked else "unknown"
            if row is None:
                c.execute("INSERT INTO disks (serial, model, size, dev, first_seen, last_seen, role, pool, state, kind, temp)"
                          " VALUES (?,?,?,?,?,?,?,?,?,?,?)",
                          (key, model, d["bytes"], name, t, t, role, pool, state, d["kind"], d["temp"]))
                if not seed:
                    event(c, t, "new", key, "%s plugged in or seen for the first time as %s (%s)" % (label(model, key), name, role))
            else:
                if row[0] == "missing":
                    event(c, t, "back", key, "%s is back as %s" % (label(model, key), name))
                c.execute("UPDATE disks SET model=?, size=?, dev=?, last_seen=?, role=?, pool=?, state=?, kind=?, temp=? WHERE serial=?",
                          (model, d["bytes"], name, t, role, pool, state, d["kind"], d["temp"], key))
            # SMART rows over time (at most one per SMART_EVERY seconds and disk; NULL where it was not readable)
            if t - last_smart.get(key, 0) >= SMART_EVERY or "--event" in args:
                vals = (d["realloc"], d["pending"], d["crc"], d["temp"], d["hours"])
                if any(v is not None for v in vals):
                    # the baseline comes from the older readings: the oldest one inside the window
                    base = c.execute("SELECT realloc, pending, crc FROM smart WHERE serial=? AND time>=? ORDER BY time LIMIT 1",
                                     (key, base_from)).fetchone()
                    c.execute("INSERT INTO smart VALUES (?,?,?,?,?,?,?)", (t, key) + vals)
                    last_smart[key] = t
                    worse, note = 0, ""
                    if base:
                        grown = [(n, b, v) for n, b, v in zip(("reallocated", "pending", "CRC"), base, vals[:3])
                                 if b is not None and v is not None and v > b]
                        if grown:
                            worse = 1
                            note = ", ".join("%s %d -> %d" % g for g in grown)
                    was = c.execute("SELECT worse FROM disks WHERE serial=?", (key,)).fetchone()[0]
                    c.execute("UPDATE disks SET worse=?, note=? WHERE serial=?", (worse, note, key))
                    if worse and not was:
                        event(c, t, "worse", key, "%s is getting worse: %s" % (label(model, key), note))
        # disks we know that lsblk no longer lists
        for r in c.execute("SELECT serial, model, state, dev FROM disks").fetchall():
            if r[0] in seen:
                continue
            if r[0].startswith("dev:"):
                c.execute("DELETE FROM disks WHERE serial=?", (r[0],))     # no serial, cannot be followed: just gone
            elif r[2] != "missing":
                c.execute("UPDATE disks SET state='missing', worse=worse WHERE serial=?", (r[0],))
                event(c, t, "missing", r[0], "%s (was %s) is not there any more" % (label(r[1], r[0]), r[3]))
        # retention
        c.execute("DELETE FROM smart WHERE time < ?", (t - SMART_KEEP_DAYS * 86400,))
        c.execute("DELETE FROM smart WHERE time < ? AND rowid NOT IN (SELECT MIN(rowid) FROM smart WHERE time < ? GROUP BY serial, time / 86400)",
                  (t - SMART_THIN_DAYS * 86400, t - SMART_THIN_DAYS * 86400))
        trim_events(c, t)
        c.execute("INSERT OR REPLACE INTO meta VALUES ('collect_ok','1')")
        c.execute("INSERT OR REPLACE INTO meta VALUES ('collect_time',?)", (str(t),))
        c.execute("INSERT OR REPLACE INTO meta VALUES ('collect_try',?)", (str(t),))
    return 0


def clean(s):
    return str(s if s is not None else "-").replace("\t", " ").replace("\n", " ")


# ---------------------------------------------------------------- the daily SMART check (docs/PLAN-disk-health.md)
COLS = ("hours", "realloc", "pending", "uncorr", "crc", "nv_crit", "nv_media", "nv_used", "nv_spare", "nv_spare_thr")
MONOTONIC = ("realloc", "crc", "nv_media", "nv_used")
RANK = {"healthy": 0, "watch": 1, "failing": 2}
NAMES = {"realloc": "reallocated", "pending": "pending", "uncorr": "offline uncorrectable", "crc": "CRC",
         "nv_crit": "NVMe critical warning", "nv_media": "NVMe media errors", "nv_used": "NVMe wear %", "nv_spare": "NVMe spare %"}


def read_readings(wake=None):
    """name -> row from disk-health.sh --readings (the only script that asks the disks); wake = names to read without -n standby."""
    cmd = [BASH, os.environ.get("HS_DISK_HEALTH") or os.path.join(HERE, "disk-health.sh"), "--readings"]
    if wake:
        cmd += ["--wake", ",".join(wake)]
    rows = {}
    for line in run(cmd, 900).splitlines():
        f = line.split("\t")
        if len(f) < 16 or not f[0]:
            continue
        r = {"name": f[0], "state": f[1], "kind": f[2], "serial": "" if f[3] == "-" else f[3], "wwn": "" if f[4] == "-" else f[4],
             "model": "" if f[15] == "-" else f[15]}
        for k, v in zip(COLS, f[5:15]):
            r[k] = num(v)
        rows[f[0]] = r
    return rows


def cmd_baseline_run(args):
    if os.environ.get("HS_STATE_NO_COLLECT"):
        return 0
    t = now()
    rows = read_readings()
    c = open_rw()
    if not rows:
        with c:
            c.execute("INSERT OR REPLACE INTO meta VALUES ('baseline_try',?)", (str(t),))
        return 0
    by_serial, by_dev = {}, {}
    for serial, dev, last_read in c.execute("SELECT serial, dev, last_read FROM baseline"):
        by_serial[serial] = last_read
        by_dev[dev] = last_read
    meta = dict(c.execute("SELECT key, value FROM meta"))
    due, wake_keys = [], []
    for name, r in rows.items():
        if r["state"] != "asleep":
            continue
        if r["serial"] and r["serial"] in by_serial:
            last = by_serial[r["serial"]]
        elif name in by_dev:
            last = by_dev[name]
        else:
            last = None
        # the last wake ATTEMPT counts too: a disk that gives no usable reading (bridge, HBA) is not woken every night
        wkey = "baseline_wake:" + (r["serial"] or name)
        tried = num(meta.get(wkey))
        if tried is not None and t - tried < WAKE_DAYS * 86400:
            continue
        if last is None or t - last >= WAKE_DAYS * 86400:
            due.append(name)
            wake_keys.append(wkey)
    if due:
        for name, r in read_readings(due).items():
            if r["state"] == "read" and name in rows:
                rows[name] = r
    with c:
        for wkey in wake_keys:
            c.execute("INSERT OR REPLACE INTO meta VALUES (?,?)", (wkey, str(t)))
        seed = c.execute("SELECT COUNT(*) FROM baseline").fetchone()[0] == 0
        for name, r in rows.items():
            if r["state"] == "read" and r["serial"]:
                process(c, t, r, seed)
            elif r["state"] == "asleep":
                if r["serial"]:
                    c.execute("UPDATE baseline SET last_try=? WHERE serial=?", (t, r["serial"]))
                else:
                    c.execute("UPDATE baseline SET last_try=? WHERE dev=?", (t, name))
        c.execute("DELETE FROM baseline WHERE last_read < ?", (t - SMART_KEEP_DAYS * 86400,))
        c.execute("INSERT OR REPLACE INTO meta VALUES ('baseline_time',?)", (str(t),))
        c.execute("INSERT OR REPLACE INTO meta VALUES ('baseline_try',?)", (str(t),))
    return 0


def process(c, t, r, seed):
    """Compare one reading with the stored one and keep the level (decisions 3 to 7 of the plan)."""
    serial, name = r["serial"], r["name"]
    lab = label(r["model"], serial)
    row = c.execute("SELECT wwn, hours, level, level_time, note, " + ", ".join(COLS[1:]) + " FROM baseline WHERE serial=?", (serial,)).fetchone()
    if row is None:
        c.execute("INSERT INTO baseline (serial, wwn, dev, kind, first_read, last_read, last_try, " + ", ".join(COLS) +
                  ", level, level_time, note) VALUES (?,?,?,?,?,?,?," + ",".join("?" * len(COLS)) + ",'healthy',?,?)",
                  (serial, r["wwn"], name, r["kind"], t, t, t) + tuple(r[k] for k in COLS) + (t, "first reading"))
        if not seed:
            event(c, t, "baseline", serial, "first SMART reading of %s as %s" % (lab, name))
        return
    st = dict(zip(("wwn", "hours", "level", "level_time", "note") + COLS[1:], row))
    reason = None
    if st["wwn"] and r["wwn"] and st["wwn"] != r["wwn"]:
        reason = "a different disk with the same serial (WWN %s -> %s)" % (st["wwn"], r["wwn"])
    elif st["hours"] is not None and r["hours"] is not None and r["hours"] + 1 < st["hours"]:
        reason = "power-on hours went down (%d -> %d)" % (st["hours"], r["hours"])
    if reason:
        c.execute("UPDATE baseline SET " + ", ".join("%s=?" % k for k in COLS) +
                  ", wwn=?, dev=?, kind=?, first_read=?, last_read=?, last_try=?, level='healthy', level_time=?, note=? WHERE serial=?",
                  tuple(r[k] for k in COLS) + (r["wwn"], name, r["kind"], t, t, t, t, "baseline taken again: " + reason, serial))
        event(c, t, "smart-reset", serial, "%s: baseline taken again, %s" % (lab, reason))
        return

    def known(k):
        return r[k] is not None and st[k] is not None

    delta = {}
    for k in COLS:
        delta[k] = r[k] - st[k] if known(k) else 0
    for k in MONOTONIC:
        if known(k) and r[k] < st[k]:
            event(c, t, "smart-reset", serial, "%s: %s went down %d -> %d (firmware or controller reset); new baseline" % (lab, NAMES[k], st[k], r[k]))
            delta[k] = 0

    def text(k):
        return "%s %d -> %d" % (NAMES[k], st[k], r[k])

    failing, watch = [], []
    if delta["pending"] > 0:
        failing.append(text("pending"))
    if delta["uncorr"] > 0:
        failing.append(text("uncorr"))
    if delta["realloc"] >= FAIL_REALLOC:
        failing.append(text("realloc"))
    if (r["nv_crit"] or 0) & ~(st["nv_crit"] or 0):
        failing.append("%s %d -> %d" % (NAMES["nv_crit"], st["nv_crit"] or 0, r["nv_crit"]))
    if delta["nv_media"] >= FAIL_MEDIA:
        failing.append(text("nv_media"))
    spare_fell = known("nv_spare") and r["nv_spare"] < st["nv_spare"]
    if spare_fell:
        thr = r["nv_spare_thr"] if r["nv_spare_thr"] is not None else st["nv_spare_thr"]
        if thr is not None and r["nv_spare"] <= thr < st["nv_spare"]:
            failing.append(text("nv_spare"))
        else:
            watch.append(text("nv_spare"))
    if 0 < delta["realloc"] < FAIL_REALLOC:
        watch.append(text("realloc"))
    if delta["crc"] > 0:
        watch.append(text("crc"))
    if 0 < delta["nv_media"] < FAIL_MEDIA:
        watch.append(text("nv_media"))
    if delta["nv_used"] >= WEAR_JUMP:
        watch.append(text("nv_used"))
    now_level = "failing" if failing else ("watch" if watch else "healthy")
    now_note = ", ".join(failing + watch)
    stored = st["level"]
    held_out = stored != "healthy" and t - (st["level_time"] or 0) >= HOLD_DAYS * 86400
    fresh = False
    if now_level != "healthy" and (RANK[now_level] >= RANK[stored] or held_out):
        # a finding at least as bad as the held level, or any finding once the hold has run out, is the level now
        level, level_time, note = now_level, t, now_note
        fresh = stored == "healthy" or RANK[now_level] > RANK[stored] or held_out
    elif held_out:
        level, level_time, note = "healthy", t, ""
    elif now_level != "healthy":
        # a lower finding during the hold: the held level stays, the finding is added to its note (never lost)
        old = st["note"] or ""
        level, level_time, note = stored, st["level_time"], (old + "; " if old else "") + now_note
    else:
        level, level_time, note = stored, st["level_time"], (st["note"] or "") if stored != "healthy" else ""
    if fresh:
        event(c, t, "smart-" + level, serial, "%s: %s since the last daily SMART check: %s"
              % (lab, "got worse" if level == "failing" else "changed", note))
    vals = [r[k] if r[k] is not None else st.get(k) for k in COLS[1:]]
    hours = r["hours"] if r["hours"] is not None else st["hours"]
    c.execute("UPDATE baseline SET hours=?, " + ", ".join("%s=?" % k for k in COLS[1:]) +
              ", wwn=?, dev=?, kind=?, last_read=?, last_try=?, level=?, level_time=?, note=? WHERE serial=?",
              [hours] + vals + [r["wwn"] or st["wwn"], name, r["kind"], t, t, level, level_time, note, serial])


def cmd_baseline():
    c = open_ro()
    if c is None:
        return 0
    try:
        for r in c.execute("SELECT b.serial, b.dev, b.kind, b.level, b.level_time, b.last_read, b.first_read, b.wwn, b.realloc, b.pending, "
                           "b.uncorr, b.crc, b.nv_crit, b.nv_media, b.nv_used, b.nv_spare, d.state, b.note "
                           "FROM baseline b LEFT JOIN disks d ON d.serial = b.serial "
                           "ORDER BY CASE b.level WHEN 'failing' THEN 0 WHEN 'watch' THEN 1 ELSE 2 END, b.dev, b.serial"):
            print("\t".join(clean(x) if x not in (None, "") else "-" for x in r))
    except sqlite3.Error:
        return 0
    return 0


def cmd_disks():
    c = open_ro()
    if c is None:
        return 0
    for r in c.execute("SELECT serial, model, size, dev, state, role, pool, first_seen, last_seen, worse, note FROM disks "
                       "ORDER BY CASE state WHEN 'missing' THEN 0 ELSE 1 END, dev, serial"):
        print("\t".join(clean(x) if x not in (None, "") else "-" for x in r))
    return 0


def cmd_events(args):
    c = open_events_ro()
    if c is None:
        return 0
    n = int(args[0]) if args and args[0].isdigit() else 30
    rows = c.execute("SELECT time, kind, subject, text FROM events WHERE source='storage' ORDER BY id DESC LIMIT ?", (n,)).fetchall()
    for r in reversed(rows):
        print("\t".join(clean(x) for x in r))
    return 0


def one_line(s):
    return re.sub(r"[\t\r\n]+", " ", s or "").strip()[:500]


def cmd_emit(args):
    """emit <source>.<kind> <subject> [text] [--level L] [--payload JSON]"""
    pos, level, payload = [], None, None
    i = 0
    while i < len(args):
        if args[i] == "--level" and i + 1 < len(args):
            level = args[i + 1]; i += 2
        elif args[i] == "--payload" and i + 1 < len(args):
            payload = args[i + 1]; i += 2
        else:
            pos.append(args[i]); i += 1
    if not pos or not re.fullmatch(r"[a-z0-9]+(\.[a-z0-9][a-z0-9-]*)+", pos[0]):
        print("usage: emit <source>.<kind> <subject> [text] [--level info|warn|error] [--payload JSON]  (a kind is <source>.<kind>, lower case)",
              file=sys.stderr)
        return 2
    source, kind = pos[0].split(".", 1)
    if level not in (None, "info", "warn", "error"):
        print("level is info, warn or error", file=sys.stderr)
        return 2
    if payload is not None:
        try:
            def no_const(name):
                raise ValueError(name)       # NaN, Infinity: not JSON
            obj = json.loads(payload, parse_constant=no_const)
            # a number too large for a float (1e400) is read as infinity: only writing it back refuses it
            payload = json.dumps(obj, allow_nan=False, separators=(",", ":")) if isinstance(obj, dict) else None
        except ValueError:
            payload = None
    subject = one_line(pos[1]) if len(pos) > 1 else ""
    text = one_line(pos[2]) if len(pos) > 2 else ""
    c = open_rw()
    t = now()
    with c:
        written = event(c, t, kind, subject, text, source, level or kind_level(source, kind), payload)
        trim_events(c, t)
    return 0 if written else 1


def cmd_event_list(args):
    c = open_events_ro()
    if c is None:
        return 0
    n, source, after, before = 50, None, 0, 0
    i = 0
    while i < len(args):
        if args[i] == "--source" and i + 1 < len(args):
            source = args[i + 1]; i += 2
        elif args[i] == "--after" and i + 1 < len(args):
            after = int(args[i + 1]) if args[i + 1].isdigit() else 0; i += 2
        elif args[i] == "--before" and i + 1 < len(args):
            before = int(args[i + 1]) if args[i + 1].isdigit() else 0; i += 2
        elif args[i].isdigit():
            n = int(args[i]); i += 1
        else:
            i += 1
    try:
        # --before ID: the page of rows older than ID (0 = no upper bound); with --after ID both bound the page
        rows = c.execute("SELECT id, time, source, kind, subject, level, text, payload FROM events WHERE id > ? AND (? = 0 OR id < ?) "
                         "AND (? IS NULL OR source = ?) ORDER BY id DESC LIMIT ?", (after, before, before, source, source, n)).fetchall()
    except sqlite3.Error:
        return 0
    for r in reversed(rows):
        print("	".join(clean(x) if x not in (None, "") else "-" for x in r))
    return 0


def cmd_audit_list(args):
    """audit-list [N]: id TAB time TAB actor TAB result (ok|failed) TAB exit TAB command, from the audit.* events, newest last."""
    n = int(args[0]) if args and args[0].isdigit() else 50
    c = open_events_ro()
    if c is None:
        return 0
    try:
        rows = c.execute("SELECT id, time, kind, subject, payload FROM events WHERE source = 'audit' ORDER BY id DESC LIMIT ?", (n,)).fetchall()
    except sqlite3.Error:
        return 0
    for i, t, kind, subject, payload in reversed(rows):
        try:
            p = json.loads(payload) if payload else {}
        except ValueError:
            p = {}
        if not isinstance(p, dict):
            p = {}
        print("	".join(clean(x) if x not in (None, "") else "-" for x in
                        (i, t, p.get("actor"), "ok" if kind == "ok" else "failed", p.get("exit"), subject)))
    return 0


def cmd_disk_events(args):
    """disk-events [N]: local time TAB label (plugged in | taken out) TAB text, newest last; the Disk events panel and hs disk events."""
    n = int(args[0]) if args and args[0].isdigit() else 30
    c = open_events_ro()
    if c is None:
        return 0
    try:
        rows = c.execute("SELECT time, kind, text FROM events WHERE source='disk' ORDER BY id DESC LIMIT ?", (n,)).fetchall()
    except sqlite3.Error:
        return 0
    names = {"plugged": "plugged in", "removed": "taken out"}
    for t, kind, text in reversed(rows):
        print("	".join((time.strftime("%Y-%m-%d %H:%M", time.localtime(t)), names.get(kind, kind), clean(text or "-"))))
    return 0


def find_disk(c, who):
    who = who.replace("/dev/", "")
    r = c.execute("SELECT serial, state, model FROM disks WHERE serial=? OR dev=? ORDER BY (serial=?) DESC, (state='missing') DESC",
                  (who, who, who)).fetchone()
    return r


def cmd_smart(args):
    c = open_ro()
    if c is None or not args:
        return 0
    r = find_disk(c, args[0])
    if not r:
        return 1
    for row in c.execute("SELECT time, realloc, pending, crc, temp, hours FROM smart WHERE serial=? ORDER BY time DESC LIMIT 200", (r[0],)):
        print("\t".join(clean(x) for x in row))
    return 0


def cmd_problems():
    c = open_ro()
    if c is None:
        return 0
    t = now()
    try:
        based = {r[0] for r in c.execute("SELECT serial FROM baseline")}
    except sqlite3.Error:
        based = set()
    for r in c.execute("SELECT serial, model, dev, last_seen, state, worse, note FROM disks"):
        serial, model, dev, last, state, worse, note = r
        if state == "missing":
            when = time.strftime("%Y-%m-%d", time.localtime(last))
            print("disk:%s:missing\tdisk %s is missing since %s (it was %s). Gone for good? Run: hs disk %s forget"
                  % (serial, label(model, serial), when, dev, serial))
        elif worse and serial not in based:
            print("disk:%s:worse\tdisk %s is getting worse: %s. Details: hs disk %s health" % (serial, label(model, serial), note, dev))
    try:
        rated = c.execute("SELECT b.serial, b.dev, b.level, b.note, d.model, d.state FROM baseline b LEFT JOIN disks d ON d.serial = b.serial "
                          "WHERE b.level IN ('watch', 'failing') ORDER BY b.serial").fetchall()
    except sqlite3.Error:
        rated = []
    for serial, dev, level, note, model, state in rated:
        if state == "missing":
            continue
        if level == "failing":
            print("disk:%s:smart-failing\tdisk %s got worse since the last daily SMART check: %s. Replace it soon. Details: hs disk %s health"
                  % (serial, label(model, serial), note, dev))
        else:
            print("disk:%s:smart-watch\tdisk %s changed since the last daily SMART check: %s. Details: hs disk baseline"
                  % (serial, label(model, serial), note))
    m = dict(c.execute("SELECT key, value FROM meta"))
    ok_t = num(m.get("collect_time"))
    if ok_t is not None and t - ok_t > STALE_S:
        print("state:stale\tthe disk inventory was not updated for %d minutes. Check: systemctl status hs-state-collect hs-deck-status"
              % ((t - ok_t) // 60))
    bt = num(m.get("baseline_time"))
    if bt is not None and t - bt > BASELINE_STALE_S:
        print("smart:stale\tthe daily SMART check has not run for %d days. Check: systemctl status hs-smart-baseline" % ((t - bt) // 86400))
    return 0


def cmd_deck_disks():
    """name bytes kind role temp as in the old deck document, only when the last collect is fresh (else nothing: the caller falls back)."""
    c = open_ro()
    if c is None:
        return 1
    m = dict(c.execute("SELECT key, value FROM meta"))
    ok_t = num(m.get("collect_time"))
    if ok_t is None or m.get("collect_ok") != "1" or now() - ok_t > int(os.environ.get("HS_STATE_FRESH", "120")):
        return 1
    for r in c.execute("SELECT dev, size, kind, role, temp FROM disks WHERE state != 'missing' ORDER BY dev"):
        print("\t".join([r[0], str(r[1] if r[1] is not None else "-"), r[2] or "-", r[3] or "-", str(r[4]) if r[4] is not None else "-"]))
    return 0


def cmd_inventory_json():
    c = open_ro()
    if c is None:
        print("null")
        return 0
    rows = c.execute("SELECT serial, model, dev, last_seen, state, worse, note FROM disks").fetchall()
    print(json.dumps({
        "known": len(rows),
        "missing": [{"serial": r[0], "model": r[1], "last_seen": r[3]} for r in rows if r[4] == "missing"],
        "worse": [{"serial": r[0], "dev": r[2], "note": r[6]} for r in rows if r[5] and r[4] != "missing"],
    }, separators=(",", ":")))
    return 0


def mask(serial):
    """The status endpoint is open to the home network: serial numbers leave the server only as their last four characters."""
    if not serial or serial.startswith("dev:"):
        return serial or ""
    return "..." + serial[-4:] if len(serial) > 4 else serial


def cmd_disks_json():
    c = open_ro()
    rows = [] if c is None else c.execute(
        "SELECT serial, model, size, dev, state, role, pool, first_seen, last_seen, worse, note FROM disks ORDER BY dev, serial").fetchall()
    print(json.dumps({"schema": 1, "disks": [
        {"id": mask(r[0]), "model": r[1], "size": r[2], "dev": r[3], "state": r[4], "role": r[5], "pool": r[6],
         "first_seen": r[7], "last_seen": r[8], "worse": bool(r[9]), "note": r[10] or ""} for r in rows]}, separators=(",", ":")))
    return 0


def cmd_events_json(args):
    c = open_events_ro()
    n = int(args[0]) if args and args[0].isdigit() else 50
    rows = [] if c is None else c.execute("SELECT time, kind, subject, text FROM events WHERE source='storage' ORDER BY id DESC LIMIT ?", (n,)).fetchall()
    print(json.dumps({"schema": 1, "events": [
        {"time": r[0], "kind": r[1], "id": mask(r[2]), "text": re.sub(r"S/N (\S+?)\)", lambda m: "S/N " + mask(m.group(1)) + ")", r[3] or "")}
        for r in rows]}, separators=(",", ":")))
    return 0


def cmd_forget(args):
    if not args:
        print("usage: forget <serial|dev> [--yes]", file=sys.stderr)
        return 1
    c = open_rw()
    r = find_disk(c, args[0])
    if not r:
        print("no such disk in the inventory: %s" % args[0], file=sys.stderr)
        return 1
    if r[1] != "missing":
        print("%s is in the machine (state %s): only a missing disk can be forgotten" % (args[0], r[1]), file=sys.stderr)
        return 2
    with c:
        c.execute("DELETE FROM disks WHERE serial=?", (r[0],))
        c.execute("DELETE FROM smart WHERE serial=?", (r[0],))
        c.execute("DELETE FROM baseline WHERE serial=?", (r[0],))
        event(c, now(), "forgotten", r[0], "%s was removed from the list on purpose" % label(r[2], r[0]))
    print(r[0])
    return 0


# ---------------------------------------------------------------- history (the last 24 hours of the status document)
HIST_EXPECTED = int(os.environ.get("DH_EXPECTED", "360"))    # readings in a full hour: one every 10 seconds
HIST_KEEP = int(os.environ.get("DH_KEEP", "72"))              # finished hours kept


def median(values):
    v = sorted(x for x in values if x is not None)
    if not v:
        return None
    n = len(v)
    return v[n // 2] if n % 2 else (v[n // 2 - 1] + v[n // 2]) / 2


def tidy(x):
    """1.0 -> 1 so the JSON reads like the one jq made from the old text files."""
    return int(x) if isinstance(x, float) and x == int(x) else x


def migrate_history(c):
    """The old files (scripts/lib/deck-history.sh) become rows once: hours, the readings of the current hour, the last counters."""
    if c.execute("SELECT value FROM meta WHERE key='history_migrated'").fetchone():
        return
    d = os.environ.get("DH_DIR") or os.path.join(STATE_DIR, "deck-history")

    def val(s):
        return None if s in ("-", "") else float(s)

    def lines(name):
        try:
            with open(os.path.join(d, name), encoding="utf-8") as f:
                return [ln.split() for ln in f if ln.strip()]
        except OSError:
            return []
    for p in lines("hours"):
        if len(p) >= 8:
            c.execute("INSERT OR IGNORE INTO hours VALUES (?,?,?,?,?,?,?,?)",
                      (int(p[0]), val(p[1]), val(p[2]), val(p[3]), val(p[4]), val(p[5]), float(p[6]), int(p[7])))
    for p in lines("samples"):
        if len(p) >= 7:
            c.execute("INSERT INTO samples VALUES (?,?,?,?,?,?,?)",
                      (int(p[0]), val(p[1]), val(p[2]), val(p[3]), val(p[4]), val(p[5]), int(p[6])))
    for p in lines("last")[:1]:
        c.execute("INSERT OR REPLACE INTO meta VALUES ('hist_last',?)", (" ".join(p),))
    c.execute("INSERT OR REPLACE INTO meta VALUES ('history_migrated',?)", (str(now()),))
    for name in ("hours", "samples", "last"):       # the old files are kept, under another name, for the day somebody wants them
        try:
            os.replace(os.path.join(d, name), os.path.join(d, name + ".migrated"))
        except OSError:
            pass


def roll_hours(c, current_hour):
    for (h,) in c.execute("SELECT DISTINCT time / 3600 FROM samples WHERE time / 3600 < ?", (current_hour,)).fetchall():
        rows = c.execute("SELECT cpu, mem, gpu, rx, tx, boot FROM samples WHERE time / 3600 = ?", (h,)).fetchall()
        n = len(rows)
        med = [median([r[i] for r in rows]) for i in range(5)]
        c.execute("INSERT OR REPLACE INTO hours VALUES (?,?,?,?,?,?,?,?)",
                  (h, med[0], med[1], med[2], med[3], med[4], round(min(1.0, n / HIST_EXPECTED), 2), 1 if any(r[5] for r in rows) else 0))
    c.execute("DELETE FROM samples WHERE time / 3600 < ?", (current_hour,))
    c.execute("DELETE FROM hours WHERE hour NOT IN (SELECT hour FROM hours ORDER BY hour DESC LIMIT ?)", (HIST_KEEP,))


def cmd_history_record(args):
    """history-record NOW RX TX CPU_TOTAL CPU_IDLE MEM_TOTAL MEM_AVAILABLE GPU_UTIL UPTIME   (an empty argument = unknown)"""
    a = (args + [""] * 9)[:9]
    t, rx, tx, ct, ci, mt, ma, gpu, up = [num(x) for x in a]
    if t is None:
        return 1
    c = open_rw()
    with c:
        migrate_history(c)
        roll_hours(c, t // 3600)
        prev = c.execute("SELECT value FROM meta WHERE key='hist_last'").fetchone()
        pt = prx = ptx = pct = pci = pup = 0
        have_prev = False
        if prev:
            try:
                pt, prx, ptx, pct, pci, pup = [int(x) for x in prev[0].split()[:6]]
                have_prev = True
            except ValueError:
                pass
        cpu = mem = rxr = txr = None
        boot = 0
        if have_prev and t > pt:
            dt = t - pt
            if rx is not None and rx >= prx:
                rxr = (rx - prx) // dt
            if tx is not None and tx >= ptx:
                txr = (tx - ptx) // dt
            if ct is not None and ci is not None and ct > pct:
                cpu = int(100 * (1 - (ci - pci) / (ct - pct)) + 0.5)
            if up is not None and up < pup:
                boot = 1
        if mt is not None and ma is not None and mt > 0:
            mem = int(100 * (1 - ma / mt) + 0.5)
        c.execute("INSERT INTO samples VALUES (?,?,?,?,?,?,?)", (t, cpu, mem, gpu, rxr, txr, boot))
        c.execute("INSERT OR REPLACE INTO meta VALUES ('hist_last',?)",
                  (" ".join(str(x or 0) for x in (t, rx, tx, ct, ci, up)),))
    return 0


def cmd_history_json(args):
    t = num(args[0]) if args else now()
    hour = (t if t is not None else now()) // 3600
    c = open_ro()
    got = {}
    if c is not None:
        try:
            for r in c.execute("SELECT hour, cpu, mem, gpu, rx, tx, up, boot FROM hours WHERE hour >= ? AND hour < ?", (hour - 24, hour)):
                got[r[0]] = r
        except sqlite3.Error:
            pass
    hours = []
    for h in range(hour - 24, hour):
        r = got.get(h)
        hours.append(None if r is None else {"t": h * 3600, "cpu": tidy(r[1]), "mem": tidy(r[2]), "gpu": tidy(r[3]),
                                              "rx": tidy(r[4]), "tx": tidy(r[5]), "up": tidy(r[6]), "boot": bool(r[7])})
    print(json.dumps({"interval_s": 3600, "hours": hours}, separators=(",", ":")))
    return 0


USAGE_EVERY = int(os.environ.get("HS_USAGE_EVERY", "3600"))
USAGE_KEEP_DAYS = 400


def cmd_usage_record(args):
    """usage-record KEY USED SIZE: at most one reading per USAGE_EVERY seconds and key; a year and a bit is kept."""
    if len(args) < 3 or not re.fullmatch(r"[A-Za-z0-9:_./-]{1,64}", args[0]):
        return 1
    used, size = num(args[1]), num(args[2])
    if used is None or size is None or size <= 0:
        return 1
    t = now()
    c = open_rw()
    with c:
        last = c.execute("SELECT MAX(time) FROM usage WHERE key=?", (args[0],)).fetchone()[0]
        if last is not None and 0 <= t - last < USAGE_EVERY:
            return 0
        c.execute("INSERT INTO usage VALUES (?,?,?,?)", (t, args[0], used, size))
        c.execute("DELETE FROM usage WHERE time < ?", (t - USAGE_KEEP_DAYS * 86400,))
    return 0


def cmd_rollup_add(args):
    """rollup-add KIND USER [--n N] [--sum S] [--time T]: add to the monthly rollup (default n 1, sum 0, time now)."""
    if len(args) < 2 or not re.fullmatch(r"[A-Za-z0-9:_.-]{1,80}", args[0]) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.@-]{0,63}", args[1]):
        return 1
    opt = {"--n": 1, "--sum": 0, "--time": now()}
    rest = args[2:]
    while rest:
        if len(rest) < 2 or rest[0] not in opt or fnum(rest[1]) is None:
            print("rollup-add: %s needs a number of 0 or more (like 2 or 90.5), got %r" % (rest[0], rest[1] if len(rest) > 1 else ""), file=sys.stderr)
            return 1
        opt[rest[0]] = fnum(rest[1])
        rest = rest[2:]
    c = open_rw()
    with c:
        rollup_add(c, int(opt["--time"]), args[1], args[0], int(opt["--n"] + 0.5), int(opt["--sum"] + 0.5))
    return 0


def cmd_rollups(args):
    """rollups [KIND [USER]]: nothing (and exit 0) when there is no database or no row."""
    c = open_ro()
    if c is None:
        return 0
    q, a = "SELECT month, user, kind, n, sum FROM rollups", []
    for col, v in zip(("kind", "user"), args[:2]):
        q += (" AND " if a else " WHERE ") + col + "=?"
        a.append(v)
    try:
        for r in c.execute(q + " ORDER BY month, user, kind", a):
            print("%s\t%s\t%s\t%d\t%d" % r)
    except sqlite3.Error:
        pass
    return 0


def cmd_usage(args):
    """usage KEY [DAYS]: nothing (and exit 0) when there is no database or no reading."""
    if not args:
        return 1
    days = num(args[1]) if len(args) > 1 else 60
    c = open_ro()
    if c is None:
        return 0
    try:
        for r in c.execute("SELECT time, used, size FROM usage WHERE key=? AND time >= ? ORDER BY time",
                           (args[0], now() - (days or 60) * 86400)):
            print("%d\t%d\t%d" % r)
    except sqlite3.Error:
        pass
    return 0


def _read_args(args, usage):
    """key, ms, rc, err from the words after read-put / read-fail"""
    key, ms, rc, err = "", None, 0, None
    i = 0
    while i < len(args):
        if args[i] == "--ms" and i + 1 < len(args):
            ms = int(args[i + 1]); i += 2
        elif args[i] == "--rc" and i + 1 < len(args):
            rc = int(args[i + 1]); i += 2
        elif args[i] == "--err" and i + 1 < len(args):
            err = args[i + 1]; i += 2
        elif not key:
            key = args[i]; i += 1
        else:
            print(usage, file=sys.stderr)
            return None
    if not re.fullmatch(r"[a-z0-9-]+( [a-z0-9-]+){0,3}", key or ""):
        print("a key is the words of a read, like: monitor disks", file=sys.stderr)
        return None
    return key, ms, rc, err


def cmd_read_put(args):
    """read-put <key> [--ms N] [--rc N]: the payload is standard input. A key is the words of the read ("monitor disks").
    A new payload counts gen up; a successful put clears err and ts_err (the entry shape of the live state, live_state.status_of)."""
    parsed = _read_args(args, "usage: read-put <key> [--ms N] [--rc N]")
    if parsed is None:
        return 1
    key, ms, rc, _ = parsed
    payload = sys.stdin.read()
    if len(payload) > 4_000_000:
        print("the output is too big to keep", file=sys.stderr)
        return 1
    c = open_rw()
    with c:
        old = c.execute("SELECT payload FROM reads WHERE key = ?", (key,)).fetchone()
        changed = old is None or old[0] != payload
        if changed:
            bump(c, ["reads:" + key])      # the collector read something new: the browser may read it again
        c.execute("INSERT INTO reads (key, payload, updated, ms, rc, gen) VALUES (?, ?, ?, ?, ?, 1) "
                  "ON CONFLICT(key) DO UPDATE SET payload = excluded.payload, updated = excluded.updated, ms = excluded.ms, rc = excluded.rc, "
                  "gen = reads.gen + ?, err = NULL, ts_err = NULL",
                  (key, payload, now(), ms, rc, 1 if changed else 0))
    return 0


def cmd_read_fail(args):
    """read-fail <key> --err TEXT [--ms N] [--rc N]: a run that gave no output. The kept payload and its time stay; err, ts_err, rc and ms record the
    failure, so status_of says `stale` while the old output is inside its ttl and `error` after. With no row yet an empty one is made (updated 0 =
    never read well). Does not count gen up and bumps no topic: nothing the browser could read changed."""
    parsed = _read_args(args, "usage: read-fail <key> --err TEXT [--ms N] [--rc N]")
    if parsed is None:
        return 1
    key, ms, rc, err = parsed
    text = " ".join(("".join(ch if ch.isprintable() else " " for ch in (err or "no output")))[:200].split()) or "no output"
    c = open_rw()
    t = now()
    with c:
        c.execute("INSERT INTO reads (key, payload, updated, ms, rc, gen, err, ts_err) VALUES (?, '', 0, ?, ?, 0, ?, ?) "
                  "ON CONFLICT(key) DO UPDATE SET ms = excluded.ms, rc = excluded.rc, err = excluded.err, ts_err = excluded.ts_err",
                  (key, ms, rc, text, t))
    return 0


def bump(c, names):
    """Count each topic one up (inserts it at 1). The caller owns the transaction."""
    t = now()
    for n in names:
        c.execute("INSERT INTO topics (topic, gen, time) VALUES (?, 1, ?) "
                  "ON CONFLICT(topic) DO UPDATE SET gen = gen + 1, time = excluded.time", (n, t))


# ADR 0026: the documents of the live-state collector and its heartbeat. Created only by live_open(), so a server
# with the switch off never gets the tables. In-process only: scripts/live-collect.py loads this file and calls these functions on one connection.
# D14: a lease per topic that an open stream wants (topic `*` = every topic: a stream without a topic set). Written by the web server, read by the
# collector and `hs sys live inspect`; a row past `until` counts for nothing, so a killed web server cannot keep the load on.
DEMAND_SCHEMA = """
CREATE TABLE IF NOT EXISTS demand (topic TEXT PRIMARY KEY, until INTEGER NOT NULL);
"""

LIVE_SCHEMA = """
CREATE TABLE IF NOT EXISTS live (topic TEXT PRIMARY KEY, payload TEXT NOT NULL, updated INTEGER NOT NULL, ms INTEGER, rc INTEGER NOT NULL DEFAULT 0,
  gen INTEGER NOT NULL DEFAULT 0, err TEXT, ts_err INTEGER, ttl INTEGER, src TEXT);
CREATE TABLE IF NOT EXISTS heartbeat (name TEXT PRIMARY KEY, time INTEGER NOT NULL, every INTEGER NOT NULL, started INTEGER NOT NULL,
  beats INTEGER NOT NULL DEFAULT 0, docs INTEGER NOT NULL DEFAULT 0, fails INTEGER NOT NULL DEFAULT 0, bytes INTEGER NOT NULL DEFAULT 0,
  slow INTEGER NOT NULL DEFAULT 0, wait_ms INTEGER NOT NULL DEFAULT 0, read INTEGER);
-- #486: the delay per topic in milliseconds, from the trigger to the new generation (collector: ms_*) and from `changed` to the page showing it
-- (browser sample: web_*). last/worst since the row exists, n samples, recent = the last DELAY_KEEP samples as a comma list (the health note looks at it).
CREATE TABLE IF NOT EXISTS live_delay (topic TEXT PRIMARY KEY, ms_last INTEGER, ms_worst INTEGER, ms_n INTEGER NOT NULL DEFAULT 0, ms_recent TEXT, ms_time INTEGER,
  web_last INTEGER, web_worst INTEGER, web_n INTEGER NOT NULL DEFAULT 0, web_recent TEXT, web_time INTEGER);
""" + DEMAND_SCHEMA

DELAY_KEEP = 20
DEMAND_LEASE = 30       # seconds a lease holds (D14); the web server renews it every 10 s while a stream wants the topic


def live_open():
    c = open_rw(threads=True)
    c.executescript(LIVE_SCHEMA)
    return c


def demand_open():
    """The connection of the web server for its leases: short busy wait (a lease never blocks anything), no migration, only the one table."""
    os.makedirs(os.path.dirname(DB) or ".", exist_ok=True)
    c = sqlite3.connect(DB, timeout=2, check_same_thread=False)
    c.execute("PRAGMA busy_timeout=2000")
    refuse_below_oldest_writer(c)              # no number: as before it, leases are written whatever the schema version is
    c.executescript(DEMAND_SCHEMA)
    return c


def demand_put(c, topics, t, lease=None):
    """Lease the topics until t + lease seconds (a topic nobody renews just runs out); expired rows are deleted here."""
    until = int(t) + int(lease or DEMAND_LEASE)
    with c:
        c.execute("DELETE FROM demand WHERE until <= ?", (int(t),))
        c.executemany("INSERT INTO demand (topic, until) VALUES (?, ?) ON CONFLICT(topic) DO UPDATE SET until = excluded.until", [(x, until) for x in topics])


def demand_active(c, t):
    """-> {topic: until} of the leases that have not run out"""
    return {k: int(u) for k, u in c.execute("SELECT topic, until FROM demand WHERE until > ?", (int(t),))}


def live_load(c):
    out = {}
    for topic, payload, rc, err, gen, updated, ts_err in c.execute("SELECT topic, payload, rc, err, gen, updated, ts_err FROM live"):
        out[topic] = {"payload": payload, "rc": rc, "err": err, "gen": gen, "updated": updated, "ts_err": ts_err}
    return out


def live_put(c, topic, payload, rc, ms, src, ttl, t):
    """A document whose output changed: gen + 1, updated = t, the failure cleared, and the counter live:<topic> up, in one transaction."""
    with c:
        c.execute("INSERT INTO live (topic, payload, updated, ms, rc, gen, err, ts_err, ttl, src) VALUES (?, ?, ?, ?, ?, 1, NULL, NULL, ?, ?) "
                  "ON CONFLICT(topic) DO UPDATE SET payload = excluded.payload, updated = excluded.updated, ms = excluded.ms, rc = excluded.rc, "
                  "gen = gen + 1, err = NULL, ts_err = NULL, ttl = excluded.ttl, src = excluded.src",
                  (topic, payload, t, ms, rc, ttl, src))
        gen = c.execute("SELECT gen FROM live WHERE topic = ?", (topic,)).fetchone()[0]
        bump(c, ["live:" + topic])
    poke()                  # after the commit: the web server reads the new counter at once
    return gen


def live_fail(c, topic, rc, ms, err, src, ttl, t):
    """A run with no output: payload, updated and gen stay; rc, ms, err, ts_err (the time this failure started), src and ttl change. No counter."""
    with c:
        c.execute("INSERT INTO live (topic, payload, updated, ms, rc, gen, err, ts_err, ttl, src) VALUES (?, '', 0, ?, ?, 0, ?, ?, ?, ?) "
                  "ON CONFLICT(topic) DO UPDATE SET rc = excluded.rc, ms = excluded.ms, err = excluded.err, ts_err = excluded.ts_err, "
                  "src = excluded.src, ttl = excluded.ttl",
                  (topic, ms, rc, err, t, ttl, src))


def live_delete(c, topic):
    with c:
        c.execute("DELETE FROM live WHERE topic = ?", (topic,))


def live_delay_put(c, topic, ms, t, web=False):
    """One delay sample (milliseconds) of a topic; web=True is a sample from a browser. Only numbers are stored."""
    p = "web" if web else "ms"
    ms = max(0, int(ms))
    with c:
        row = c.execute("SELECT %s_worst, %s_n, %s_recent FROM live_delay WHERE topic = ?" % (p, p, p), (topic,)).fetchone()
        if row is None:
            c.execute("INSERT INTO live_delay (topic) VALUES (?)", (topic,))
            row = (None, 0, None)
        recent = [x for x in (row[2] or "").split(",") if x.isdigit()][-(DELAY_KEEP - 1):] + [str(ms)]
        c.execute("UPDATE live_delay SET %s_last = ?, %s_worst = ?, %s_n = ?, %s_recent = ?, %s_time = ? WHERE topic = ?" % ((p,) * 5),
                  (ms, max(ms, row[0] or 0), (row[1] or 0) + 1, ",".join(recent), int(t), topic))


def live_beat(c, name, every, started, t, counts, read):
    """The one heartbeat row of the collector; counts are cumulative since `started`."""
    with c:
        c.execute("INSERT INTO heartbeat (name, time, every, started, beats, docs, fails, bytes, slow, wait_ms, read) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) "
                  "ON CONFLICT(name) DO UPDATE SET time = excluded.time, every = excluded.every, started = excluded.started, beats = excluded.beats, "
                  "docs = excluded.docs, fails = excluded.fails, bytes = excluded.bytes, slow = excluded.slow, wait_ms = excluded.wait_ms, read = excluded.read",
                  (name, t, every, started, counts.get("beats", 0), counts.get("docs", 0), counts.get("fails", 0), counts.get("bytes", 0),
                   counts.get("slow", 0), counts.get("wait_ms", 0), read))


def event_topic_rows():
    """{kind: [topic]} from scripts/lib/event-topics.tsv (named events, docs/PLAN-live-interface.md step 13)."""
    out = {}
    try:
        with open(os.environ.get("HS_EVENT_TOPICS", os.path.join(HERE, "lib", "event-topics.tsv")), encoding="utf-8") as f:
            for line in f:
                p = line.rstrip("\r\n").split("\t")
                if p[0] and not p[0].startswith("#") and len(p) > 1:
                    out[p[0]] = [t for t in p[1].split(",") if t and t != "-"]
    except OSError:
        pass
    return out


def expand_topics(args):
    """topic names as given; event:<kind> = the topics of that named event (event-topics.tsv); <kind>:<name> whose kind has a row
    resource.<kind> in event-topics.tsv = a resource a core change touched (instance:web, OP5): the topics of that row; any other word with a
    colon is a counter of its own (reads:jobs-records, live:probe) and stays as given; @group = every live topic of that change area and of
    `any`; --all or * = every live topic (scripts/lib/live-topics.tsv, column 6 = groups). Without the list the names stay as given. The core
    sends only kinds that have a row (system/scripts.rs REFRESH_KINDS) and asks for --all otherwise."""
    rows = []
    try:
        with open(os.environ.get("HS_LIVE_TOPICS", os.path.join(HERE, "lib", "live-topics.tsv")), encoding="utf-8") as f:
            for line in f:
                p = line.rstrip("\r\n").split("\t")
                if p[0] and not p[0].startswith("#"):
                    rows.append((p[0], (p[5] if len(p) > 5 else "-").split(",")))
    except OSError:
        pass
    out = []
    kinds = None
    for a in args:
        if a.startswith("event:"):
            if kinds is None:
                kinds = event_topic_rows()
            out += expand_topics(kinds.get(a[6:]) or ["@system"])      # a kind may list topics and @groups; an unknown kind: @system
        elif ":" in a:
            if kinds is None:
                kinds = event_topic_rows()
            words = kinds.get("resource." + a.split(":", 1)[0])
            out += expand_topics(words) if words else [a]      # no resource.<kind> row: a counter of its own (reads:jobs-records), as given
        elif a in ("--all", "*"):
            out += [r[0] for r in rows]
        elif a.startswith("@"):
            out += [t for t, groups in rows if a[1:] in groups or "any" in groups]
        else:
            out.append(a)
    return list(dict.fromkeys(out))


def cmd_topic_bump(args):
    """Best effort and silent: no database folder (a test box), not root, a busy database: nothing happens and the exit code is 0."""
    names = [n for n in expand_topics(args) if re.fullmatch(r"[A-Za-z0-9_:. -]{1,64}", n)]
    wl = os.environ.get("HS_LIVE_WAKE_LOG")
    if wl and names:      # test knob and measure: how many topics each change wakes
        try:
            with open(wl, "a", encoding="utf-8") as f:
                f.write("%s\t%d\n" % (" ".join(args), len(names)))
        except OSError:
            pass
    if not names or not os.path.isdir(os.path.dirname(DB) or "."):
        return 0
    try:
        c = open_rw()
        with c:
            bump(c, names)
        c.close()
    except (sqlite3.Error, OSError):
        return 0
    poke()
    return 0


def cmd_demand_put(args):
    """demand-put <topic>...: lease the topics for DEMAND_LEASE seconds, as the web server did from Python (docs/PLAN-live-interface.md D14). Best
    effort and silent like topic-bump: no database folder or a busy database writes nothing and the exit code is 0; a word that is no topic is 1."""
    if not 1 <= len(args) <= 256 or not all(a == "*" or re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.:@=-]{0,127}", a) for a in args):
        return 1
    if not os.path.isdir(os.path.dirname(DB) or "."):
        return 0
    try:
        c = demand_open()
        try:
            demand_put(c, sorted(set(args)), time.time())
        finally:
            c.close()
    except (sqlite3.Error, OSError):
        pass
    return 0


def cmd_live_sample(args):
    """live-sample <topic> <ms>: a browser sample of the delay of a topic (web-serve.py calls it). Best effort and silent like topic-bump."""
    if len(args) != 2 or not re.fullmatch(r"[A-Za-z0-9_.@-]{1,64}", args[0]) or not args[1].isdigit() or int(args[1]) > 600000:
        return 1
    if not os.path.isdir(os.path.dirname(DB) or "."):
        return 0
    try:
        c = open_rw()
        c.executescript(LIVE_SCHEMA)
        live_delay_put(c, args[0], int(args[1]), now(), web=True)
        c.close()
    except (sqlite3.Error, OSError):
        pass
    return 0


def cmd_read_get(args):
    c = open_ro()
    if c is None or len(args) != 1:
        return 1
    try:
        row = c.execute("SELECT payload FROM reads WHERE key = ?", (args[0],)).fetchone()
    except sqlite3.Error:
        return 1
    if row is None:
        return 1
    sys.stdout.write(row[0])
    return 0


def _read_intervals():
    """key -> seconds from the list the collector works through (HS_COLLECTED_FILE, default scripts/lib/collected-reads.tsv)"""
    path = os.environ.get("HS_COLLECTED_FILE") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib", "collected-reads.tsv")
    out = {}
    try:
        with open(path, encoding="utf-8") as f:
            for line in f:
                parts = line.rstrip("\n").split("\t")
                if parts[0] and not parts[0].startswith("#"):
                    out[parts[0]] = int(parts[1]) if len(parts) > 1 and parts[1].isdigit() else 30
    except OSError:
        pass
    return out


def cmd_reads():
    """key TAB age TAB ms TAB rc TAB bytes TAB status TAB gen TAB err TAB err-age; since #324 the last four (the entry shape of the live state).
    age -1 = never read well (no good output yet); status = live_state.status_of of the row (fresh|stale|error|expired); err and err-age `-` when the
    last run was fine. An old database that is not migrated yet gives the first five columns and `-` for the rest."""
    c = open_ro()
    if c is None:
        return 0
    import live_state
    every = _read_intervals()
    t = now()
    try:
        rows = c.execute("SELECT key, updated, ms, rc, length(payload), gen, err, ts_err, ttl FROM reads ORDER BY updated").fetchall()
    except sqlite3.Error:
        try:
            rows = [r + (0, None, None, None) for r in c.execute("SELECT key, updated, ms, rc, length(payload) FROM reads ORDER BY updated")]
        except sqlite3.Error:
            return 0
    for key, updated, ms, rc, size, gen, err, ts_err, ttl in rows:
        doc = {"ts": updated, "err": err, "ts_err": ts_err, "ttl": ttl}
        status = live_state.status_of(doc, every.get(key, 30), t)
        age = max(0, t - updated) if updated else -1
        print("%s\t%d\t%s\t%d\t%d\t%s\t%d\t%s\t%s" % (
            key, age, "-" if ms is None else ms, rc, size, status, gen or 0,
            err or "-", "-" if not err or ts_err is None else max(0, t - ts_err)))
    return 0


def main(argv):
    if len(argv) < 2:
        print(__doc__)
        return 1
    cmd, args = argv[1], argv[2:]
    try:
        sys.stdout.reconfigure(newline="\n")     # no CRLF on a Windows workstation
    except (AttributeError, ValueError):
        pass
    if cmd == "collect":
        return collect(args)
    if cmd == "baseline-run":
        return cmd_baseline_run(args)
    if cmd == "baseline":
        return cmd_baseline()
    if cmd == "disks":
        return cmd_disks()
    if cmd == "events":
        return cmd_events(args)
    if cmd == "emit":
        return cmd_emit(args)
    if cmd == "event-kinds":
        return cmd_event_kinds(args)
    if cmd == "audit-list":
        return cmd_audit_list(args)
    if cmd == "disk-events":
        return cmd_disk_events(args)
    if cmd == "event-list":
        return cmd_event_list(args)
    if cmd == "smart":
        return cmd_smart(args)
    if cmd == "problems":
        return cmd_problems()
    if cmd == "deck-disks":
        return cmd_deck_disks()
    if cmd == "inventory-json":
        return cmd_inventory_json()
    if cmd == "forget":
        return cmd_forget(args)
    if cmd == "disks-json":
        return cmd_disks_json()
    if cmd == "events-json":
        return cmd_events_json(args)
    if cmd == "history-record":
        return cmd_history_record(args)
    if cmd == "history":
        return cmd_history_json(args)
    if cmd == "usage-record":
        return cmd_usage_record(args)
    if cmd == "usage":
        return cmd_usage(args)
    if cmd == "rollup-add":
        return cmd_rollup_add(args)
    if cmd == "rollups":
        return cmd_rollups(args)
    if cmd == "read-put":
        return cmd_read_put(args)
    if cmd == "topic-bump":
        return cmd_topic_bump(args)
    if cmd == "demand-put":
        return cmd_demand_put(args)
    if cmd == "live-sample":
        return cmd_live_sample(args)
    if cmd == "read-fail":
        return cmd_read_fail(args)
    if cmd == "read-get":
        return cmd_read_get(args)
    if cmd == "reads":
        return cmd_reads()
    print("unknown command: %s" % cmd, file=sys.stderr)
    return 1


if __name__ == "__main__":
    try:
        rc = main(sys.argv)
        if rc == 0 and len(sys.argv) > 1 and sys.argv[1] in POKE_CMDS:
            poke()
        sys.exit(rc)
    except SchemaTooNew as e:
        print("hs: %s" % e, file=sys.stderr)
        sys.exit(1)

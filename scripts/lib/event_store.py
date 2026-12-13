#!/usr/bin/env python3
"""Which file holds the event log, and the one write into history.db (ADR 0042). The setting `historyStore` (config/schema.toml, one file in
the settings directory) is `state` (state.db, the default) or `history` (history.db). The same rule as rust/hobnix-core/src/db/history_store.rs.
The core makes history.db and moves the old events into it first; this module never makes the file and writes only after that move.
Standard library only."""
import os
import sqlite3

SCHEMA_VERSION = 1      # the schema of history.db this module writes (rust/hobnix-core/src/db/history.rs HISTORY_SCHEMA_VERSION)
MOVED_KEY = "events_moved_up_to"
CLASSES = ("important", "normal", "ephemeral", "metric")


class HistoryError(Exception):
    """history.db cannot take the event now; the message says why in one line."""


def state_dir(environ=os.environ):
    return environ.get("HS_STATE_DIR", "/var/lib/hs")


def history_store(environ=os.environ):
    """`state` or `history`. No file or an empty one is `state`; any other value raises ValueError, so that no program writes events where
    another does not read them."""
    directory = environ.get("HS_SETTINGS_DIR") or os.path.join(state_dir(environ), "settings")
    try:
        with open(os.path.join(directory, "historyStore"), encoding="utf-8") as f:
            value = f.readline().strip()
    except OSError:
        return "state"
    if value in ("", "state"):
        return "state"
    if value == "history":
        return "history"
    raise ValueError('historyStore is "%s": it must be "state" or "history"' % value)


def history_db(environ=os.environ):
    return environ.get("HS_HISTORY_DB") or os.path.join(state_dir(environ), "history.db")


def state_db(environ=os.environ):
    return environ.get("HS_STATE_DB") or os.path.join(state_dir(environ), "state.db")


def read_path(environ=os.environ):
    """The file a reader opens read-only. A setting that cannot be read is no reason to stop reading: the state database stays, as before
    the setting existed."""
    try:
        return history_db(environ) if history_store(environ) == "history" else state_db(environ)
    except ValueError:
        return state_db(environ)


def write_event(t, kind, subject, text, source, level, payload, cls="normal", environ=os.environ):
    """One INSERT into history.db with the class stored on the row. Raises HistoryError when the file is not there, is of another schema
    version, or the old events were not moved first (new ids would clash with the kept ones)."""
    path = history_db(environ)
    if cls not in CLASSES:
        raise HistoryError("unknown event class %s" % cls)
    if not os.path.isfile(path):
        raise HistoryError("no history database at %s: the move of the old events makes it" % path)
    try:
        c = sqlite3.connect("file:%s?mode=rw" % path.replace("\\", "/"), uri=True, timeout=30)
    except sqlite3.Error as e:
        raise HistoryError("history.db: %s" % e)
    try:
        c.execute("PRAGMA busy_timeout=30000")
        version = c.execute("PRAGMA user_version").fetchone()[0]
        if version != SCHEMA_VERSION:
            raise HistoryError("history.db has schema version %d, this release writes %d" % (version, SCHEMA_VERSION))
        with c:
            moved = c.execute("SELECT 1 FROM meta WHERE key = ?", (MOVED_KEY,)).fetchone()
            if moved is None:
                raise HistoryError("history.db has no moved events yet: move the old events before the log is written there")
            c.execute("INSERT INTO events (time, kind, subject, text, source, level, payload, class) VALUES (?,?,?,?,?,?,?,?)",
                      (t, kind, subject, text, source, level, payload, cls))
    except sqlite3.Error as e:
        raise HistoryError("history.db: %s" % e)
    finally:
        c.close()

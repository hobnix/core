//! What the event streams of the web interface read from the state database (ADR 0026, ADR 0005), read-only, as `Events.read_counters`,
//! `read_heartbeat`, `read_events` and `poll_events` of scripts/web-serve.py do: no file is made, nothing is written, and a database without
//! the table says "nothing yet". The file of the event log is the caller's (the setting `historyStore`, [`super::history_store`]).

use super::database_error;
use crate::Result;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// As long as web-serve.py waits for a writer.
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

/// The most rows `read_events_after` gives when the caller names no limit (`1000` of web-serve.py).
pub const DEFAULT_ROWS: usize = 1000;

/// The heartbeat of the collector `hs-live`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heartbeat {
    /// When it beat last (epoch seconds).
    pub time: i64,
    /// How often it beats (seconds).
    pub every: i64,
}

/// One row of the event log, as a stream sends it.
#[derive(Debug, Clone, PartialEq)]
pub struct EventRow {
    /// The row id.
    pub id: i64,
    /// When it happened (epoch seconds).
    pub time: i64,
    /// Where it came from.
    pub source: String,
    /// Its kind.
    pub kind: String,
    /// What it is about; empty when none.
    pub subject: String,
    /// Its level.
    pub level: String,
    /// Its text; empty when none.
    pub text: String,
    /// Its payload when that is JSON; None when there is none or it is no JSON.
    pub payload: Option<Value>,
}

impl EventRow {
    /// The row as a page gets it: `id`, `time`, `source`, `kind`, `subject`, `level`, `text`, `payload` in this order.
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "time": self.time,
            "source": self.source,
            "kind": self.kind,
            "subject": self.subject,
            "level": self.level,
            "text": self.text,
            "payload": self.payload,
        })
    }
}

/// What a read of the rows after an id gives.
#[derive(Debug, Clone, PartialEq)]
pub enum EventsAfter {
    /// The rows, oldest first.
    Rows(Vec<EventRow>),
    /// The gap is not served: the id is older than the oldest kept row, newer than the newest, or too many rows behind.
    Resync,
}

fn open(path: &Path) -> Result<Option<Connection>> {
    if !path.is_file() {
        return Ok(None);
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = database_error(Connection::open_with_flags(path, flags))?;
    database_error(connection.busy_timeout(BUSY_TIMEOUT))?;
    database_error(connection.pragma_update(None, "query_only", 1))?;
    Ok(Some(connection))
}

fn has_table(connection: &Connection, name: &str) -> Result<bool> {
    database_error(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |row| row.get(0),
    ))
}

/// The change counters, topic to generation (the table `topics`); empty while there is no file or table.
///
/// # Errors
/// `Failed` when the file cannot be read now (busy, no database): the caller keeps what it knows.
pub fn read_counters(path: &Path) -> Result<BTreeMap<String, i64>> {
    let Some(connection) = open(path)? else {
        return Ok(BTreeMap::new());
    };
    if !has_table(&connection, "topics")? {
        return Ok(BTreeMap::new());
    }
    let mut statement = database_error(connection.prepare("SELECT topic, gen FROM topics"))?;
    let rows = database_error(statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?))))?;
    let mut counters = BTreeMap::new();
    for row in rows {
        let (topic, generation): (String, i64) = database_error(row)?;
        counters.insert(topic, generation);
    }
    Ok(counters)
}

/// The heartbeat row of `hs-live`; None while there is no file, table or row.
///
/// # Errors
/// `Failed` when the file cannot be read now.
pub fn read_heartbeat(path: &Path) -> Result<Option<Heartbeat>> {
    let Some(connection) = open(path)? else {
        return Ok(None);
    };
    if !has_table(&connection, "heartbeat")? {
        return Ok(None);
    }
    let mut statement = database_error(
        connection.prepare("SELECT time, every FROM heartbeat WHERE name = 'hs-live'"),
    )?;
    let mut rows = database_error(statement.query_map([], |row| {
        Ok(Heartbeat {
            time: row.get(0)?,
            every: row.get(1)?,
        })
    }))?;
    rows.next().transpose().map_err(super::database)
}

/// The id of the newest event; None while the log is empty or there is no file or table. The baseline of a watcher: what is there now
/// is no news.
///
/// # Errors
/// `Failed` when the file cannot be read now.
pub fn newest_event_id(path: &Path) -> Result<Option<i64>> {
    let Some(connection) = open(path)? else {
        return Ok(None);
    };
    if !has_table(&connection, "events")? {
        return Ok(None);
    }
    database_error(connection.query_row("SELECT MAX(id) FROM events", [], |row| row.get(0)))
}

/// The rows with an id above `after`, oldest first, at most `limit`. With `strict` (a stream that comes back with `Last-Event-ID`) a gap that
/// is not served is [`EventsAfter::Resync`] instead: no file, an id older than the oldest kept row or newer than the newest, or more than
/// `limit` rows behind.
///
/// # Errors
/// `Failed` when the file cannot be read now.
pub fn read_events_after(
    path: &Path,
    after: i64,
    limit: usize,
    strict: bool,
) -> Result<EventsAfter> {
    let Some(connection) = open(path)? else {
        return Ok(if strict && after > 0 {
            EventsAfter::Resync
        } else {
            EventsAfter::Rows(Vec::new())
        });
    };
    if !has_table(&connection, "events")? {
        return Ok(EventsAfter::Rows(Vec::new()));
    }
    let count = i64::try_from(limit).unwrap_or(i64::MAX);
    if strict && after > 0 {
        let (lowest, highest): (Option<i64>, Option<i64>) = database_error(connection.query_row(
            "SELECT MIN(id), MAX(id) FROM events",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ))?;
        let (Some(lowest), Some(highest)) = (lowest, highest) else {
            return Ok(EventsAfter::Rows(Vec::new()));
        };
        let behind: i64 = database_error(connection.query_row(
            "SELECT COUNT(*) FROM events WHERE id > ?1",
            [after],
            |row| row.get(0),
        ))?;
        if after > highest || after.saturating_add(1) < lowest || behind > count {
            return Ok(EventsAfter::Resync);
        }
    }
    let mut statement = database_error(connection.prepare(
        "SELECT id, time, source, kind, subject, level, text, payload FROM events WHERE id > ?1 ORDER BY id LIMIT ?2",
    ))?;
    let rows = database_error(statement.query_map([after, count], |row| {
        let payload: Option<String> = row.get(7)?;
        Ok(EventRow {
            id: row.get(0)?,
            time: row.get(1)?,
            source: row.get(2)?,
            kind: row.get(3)?,
            subject: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
            level: row.get(5)?,
            text: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
            payload: payload
                .filter(|text| !text.is_empty())
                .and_then(|text| serde_json::from_str(&text).ok()),
        })
    }))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(database_error(row)?);
    }
    Ok(EventsAfter::Rows(out))
}

#[cfg(test)]
mod tests;

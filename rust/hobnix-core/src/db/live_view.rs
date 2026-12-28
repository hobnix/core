//! The read side of the live state for `hs sys live` (`db_read`, `delays_read` and `demand_read` of `scripts/live_state.py`): read-only,
//! no file is made, and a database without a table has nothing of it.

use super::database_error;
use crate::Result;
use rusqlite::{Connection, OpenFlags};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// As long as `live_state.py` waits for a writer.
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

/// A row of the table `live`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredDocument {
    /// What the command printed.
    pub out: String,
    /// Its exit code.
    pub rc: Option<i64>,
    /// The generation.
    pub generation: i64,
    /// The second of the last change.
    pub updated: i64,
    /// The text of the failure.
    pub err: Option<String>,
    /// The second the failure began.
    pub failed_at: Option<i64>,
    /// The seconds it counts as fresh.
    pub ttl: Option<i64>,
    /// The words of the read.
    pub source: Option<String>,
}

/// The documents and the heartbeat of the collector.
#[derive(Debug, Default)]
pub struct Stored {
    /// Topic to document.
    pub documents: BTreeMap<String, StoredDocument>,
    /// `(time, every)` of the heartbeat.
    pub beat: Option<(i64, i64)>,
}

/// The delay samples of a topic (table `live_delay`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delays {
    /// From the trigger to the new generation: last, worst, how many.
    pub collector: [Option<i64>; 3],
    /// From the trigger to the page showing it: last, worst, how many.
    pub browser: [Option<i64>; 3],
    /// The last samples of each kind.
    pub collector_recent: Vec<i64>,
    /// As `collector_recent`, of the browser.
    pub browser_recent: Vec<i64>,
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

/// The documents and the heartbeat of the database at `path`; nothing when there is no file or one of the tables is missing.
///
/// # Errors
/// `Failed` with the `SQLite` message when the file cannot be read now.
pub fn read(path: &Path) -> Result<Stored> {
    let Some(connection) = open(path)? else {
        return Ok(Stored::default());
    };
    if !(has_table(&connection, "live")? && has_table(&connection, "heartbeat")?) {
        return Ok(Stored::default());
    }
    let mut statement = database_error(
        connection
            .prepare("SELECT topic, payload, rc, gen, updated, err, ts_err, ttl, src FROM live"),
    )?;
    let rows = database_error(statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            StoredDocument {
                out: row.get(1)?,
                rc: row.get(2)?,
                generation: row.get(3)?,
                updated: row.get(4)?,
                err: row.get(5)?,
                failed_at: row.get(6)?,
                ttl: row.get(7)?,
                source: row.get(8)?,
            },
        ))
    }))?;
    let documents = database_error(rows.collect())?;
    let mut beating = database_error(
        connection.prepare("SELECT time, every FROM heartbeat WHERE name = 'hs-live'"),
    )?;
    let mut beats = database_error(beating.query_map([], |row| Ok((row.get(0)?, row.get(1)?))))?;
    let beat = database_error(beats.next().transpose())?;
    Ok(Stored { documents, beat })
}

fn samples(text: Option<String>) -> Vec<i64> {
    text.unwrap_or_default()
        .split(',')
        .filter(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        .filter_map(|part| part.parse().ok())
        .collect()
}

fn delay_rows(connection: &Connection) -> rusqlite::Result<BTreeMap<String, Delays>> {
    let mut statement = connection.prepare(
        "SELECT topic, ms_last, ms_worst, ms_n, ms_recent, web_last, web_worst, web_n, web_recent FROM live_delay",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            Delays {
                collector: [row.get(1)?, row.get(2)?, row.get(3)?],
                collector_recent: samples(row.get(4)?),
                browser: [row.get(5)?, row.get(6)?, row.get(7)?],
                browser_recent: samples(row.get(8)?),
            },
        ))
    })?;
    rows.collect()
}

/// The delay samples; none when they cannot be read (a measure, nothing depends on it).
pub fn delays(path: &Path) -> BTreeMap<String, Delays> {
    match open(path) {
        Ok(Some(connection)) => delay_rows(&connection).unwrap_or_default(),
        _ => BTreeMap::new(),
    }
}

fn lease_rows(connection: &Connection, now: i64) -> rusqlite::Result<BTreeMap<String, i64>> {
    let mut statement = connection.prepare("SELECT topic, until FROM demand WHERE until > ?1")?;
    let rows = statement.query_map([now], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

/// The leases that have not run out; none when they cannot be read.
pub fn leases(path: &Path, now: i64) -> BTreeMap<String, i64> {
    match open(path) {
        Ok(Some(connection)) => lease_rows(&connection, now).unwrap_or_default(),
        _ => BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;

    #[test]
    fn no_file_and_missing_tables_give_nothing() {
        let dir = TempDir::new("live-view-none");
        let path = dir.0.join("state.db");
        assert!(read(&path).expect("read").documents.is_empty());
        assert!(!path.exists());
        Connection::open(&path)
            .expect("open")
            .execute_batch("CREATE TABLE meta (key TEXT);")
            .expect("sql");
        assert!(read(&path).expect("read").documents.is_empty());
        assert!(delays(&path).is_empty());
        assert!(leases(&path, 0).is_empty());
    }

    #[test]
    fn samples_skip_what_is_no_number() {
        assert_eq!(samples(Some("5,,x,-1,7".to_string())), [5, 7]);
        assert!(samples(None).is_empty());
    }
}

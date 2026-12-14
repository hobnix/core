//! Reading one document of the table `live` (ADR 0026) read-only, as `db_read` of `scripts/live_state.py` does: no file is made, nothing
//! is written, and a database without the table has no document.

use super::database_error;
use crate::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::Path;
use std::time::Duration;

/// As long as `live_state.py` waits for a writer.
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

/// The part of a live document a reader of its output needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveDocument {
    /// What the command of the topic printed (`payload`).
    pub out: String,
    /// Its exit code (`rc`).
    pub rc: i64,
}

/// The document of `topic` in the state database at `path`; None when there is no file, no table `live` or no row.
///
/// # Errors
/// `Failed` with the `SQLite` message when the file cannot be opened or read now (a file that is no database, one that stays locked).
pub fn read_document(path: &Path, topic: &str) -> Result<Option<LiveDocument>> {
    if !path.is_file() {
        return Ok(None);
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = database_error(Connection::open_with_flags(path, flags))?;
    database_error(connection.busy_timeout(BUSY_TIMEOUT))?;
    database_error(connection.pragma_update(None, "query_only", 1))?;
    // a database from before the table: asked first, so that no error is told apart by its text
    let has_table: bool = database_error(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'live')",
        [],
        |row| row.get(0),
    ))?;
    if !has_table {
        return Ok(None);
    }
    database_error(
        connection
            .query_row(
                "SELECT payload, rc FROM live WHERE topic = ?1",
                [topic],
                |row| {
                    Ok(LiveDocument {
                        out: row.get(0)?,
                        rc: row.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    })
                },
            )
            .optional(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;

    fn database(dir: &TempDir, sql: &str) -> std::path::PathBuf {
        let path = dir.0.join("state.db");
        let connection = Connection::open(&path).expect("open");
        connection.execute_batch(sql).expect("sql");
        path
    }

    #[test]
    fn a_row_gives_its_output_and_code() {
        let dir = TempDir::new("live-row");
        let path = database(
            &dir,
            "CREATE TABLE live (topic TEXT PRIMARY KEY, payload TEXT NOT NULL, updated INTEGER NOT NULL, rc INTEGER NOT NULL DEFAULT 0);
             INSERT INTO live VALUES ('status', 'instances\t3\t4\n', 1, 2);",
        );
        let found = read_document(&path, "status").expect("read");
        assert_eq!(
            found,
            Some(LiveDocument {
                out: "instances\t3\t4\n".to_string(),
                rc: 2
            })
        );
        assert_eq!(read_document(&path, "disks").expect("read"), None);
    }

    #[test]
    fn no_file_and_no_table_give_no_document() {
        let dir = TempDir::new("live-none");
        assert_eq!(
            read_document(&dir.0.join("state.db"), "status").expect("read"),
            None
        );
        assert!(!dir.0.join("state.db").exists());
        let path = database(&dir, "CREATE TABLE meta (key TEXT);");
        assert_eq!(read_document(&path, "status").expect("read"), None);
    }

    #[test]
    fn a_file_that_is_no_database_is_an_error() {
        let dir = TempDir::new("live-junk");
        let path = dir.0.join("state.db");
        std::fs::write(&path, "not a database, just some text that is long enough").expect("write");
        assert!(read_document(&path, "status").is_err());
    }
}

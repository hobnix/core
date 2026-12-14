//! `/var/lib/hs/history.db` (hobnix/core#1340, ADR 0034, ADR 0042): events, job records and their daily totals in one file, so one
//! transaction saves them together. Only the core makes and migrates this file; Python never writes it. This step makes the file and its
//! schema and nothing else: no event or job is written here yet, and `state.db` is not touched.

pub mod events;
pub mod housekeeping;
pub mod job_import;
pub mod job_read;
pub mod moving;
pub mod status;

use super::{check_sqlite, database_error};
use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

/// The schema this release writes. A higher number in the file is refused; a lower one is migrated by `STEPS`.
pub const HISTORY_SCHEMA_VERSION: i64 = 1;

const BUSY_TIMEOUT: Duration = Duration::from_secs(30);

/// Version 1. Events keep the columns of `state.db` `events` (ids are copied by the move and never reused: AUTOINCREMENT), and add the class
/// stored on the row when it is written, a repeat count with the first time, and the package. Jobs have typed fields, not JSON, and keep the
/// whole record as it was for `sys jobs record`. `daily` is updated in the transaction that saves a job result. `stats` says when a
/// meaning of the totals began. `rollups` moves from `state.db` unchanged.
const SCHEMA_V1: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  time INTEGER NOT NULL,
  kind TEXT NOT NULL,
  subject TEXT,
  text TEXT,
  source TEXT NOT NULL DEFAULT 'storage',
  level TEXT NOT NULL DEFAULT 'info',
  payload TEXT,
  v INTEGER NOT NULL DEFAULT 1,
  class TEXT NOT NULL DEFAULT 'normal' CHECK (class IN ('important', 'normal', 'ephemeral', 'metric')),
  package TEXT,
  person TEXT,
  repeats INTEGER NOT NULL DEFAULT 1,
  first_time INTEGER
);
CREATE INDEX events_time ON events (time);
CREATE INDEX events_kind ON events (kind, time);
CREATE INDEX events_class ON events (class, time);
CREATE TABLE jobs (
  id TEXT PRIMARY KEY,
  key TEXT,
  operation TEXT NOT NULL,
  target TEXT,
  person TEXT,
  source TEXT,
  parent TEXT,
  state TEXT NOT NULL,
  queued INTEGER,
  started INTEGER,
  ended INTEGER,
  duration_ms INTEGER,
  exit INTEGER,
  error_code TEXT,
  error_text TEXT,
  destructive INTEGER NOT NULL DEFAULT 0,
  details TEXT,
  output TEXT,
  record TEXT NOT NULL,
  imported_from TEXT
);
CREATE INDEX jobs_ended ON jobs (ended);
CREATE INDEX jobs_operation ON jobs (operation, target, ended);
CREATE INDEX jobs_state ON jobs (state);
CREATE TABLE daily (
  day TEXT NOT NULL,
  operation TEXT NOT NULL,
  target TEXT NOT NULL DEFAULT '',
  count INTEGER NOT NULL DEFAULT 0,
  failures INTEGER NOT NULL DEFAULT 0,
  duration_ms INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (day, operation, target)
) WITHOUT ROWID;
CREATE TABLE stats (version INTEGER PRIMARY KEY, since INTEGER NOT NULL, note TEXT NOT NULL);
CREATE TABLE rollups (
  month TEXT NOT NULL, user TEXT NOT NULL, kind TEXT NOT NULL, n INTEGER NOT NULL DEFAULT 0, sum INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (month, user, kind)
);
INSERT INTO stats (version, since, note) VALUES (1, CAST(strftime('%s', 'now') AS INTEGER), 'first collection: totals by day, operation and target');
";

/// The migrations from an older version: `(version it leads to, SQL)`, in order. Empty while version 1 is the first.
const STEPS: &[(i64, &str)] = &[];

/// An open `history.db` that this program may write.
#[derive(Debug)]
pub struct HistoryDb {
    connection: Connection,
}

fn user_version(connection: &Connection) -> Result<i64> {
    database_error(connection.query_row("PRAGMA user_version", [], |row| row.get(0)))
}

fn journal_mode(connection: &Connection) -> Result<String> {
    database_error(connection.query_row("PRAGMA journal_mode", [], |row| row.get(0)))
}

fn is_empty_database(connection: &Connection) -> Result<bool> {
    let tables: i64 = database_error(connection.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
        [],
        |row| row.get(0),
    ))?;
    Ok(tables == 0)
}

fn refuse_newer(have: i64) -> Result<()> {
    if have > HISTORY_SCHEMA_VERSION {
        return Err(Error::refused(format!(
            "history.db has schema version {have}, this release knows up to {HISTORY_SCHEMA_VERSION}: it was written by a newer release"
        )));
    }
    Ok(())
}

fn make_schema(connection: &mut Connection) -> Result<()> {
    let transaction = database_error(
        connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate),
    )?;
    // another process may have made it while this one waited for the lock
    if is_empty_database(&transaction)? {
        database_error(transaction.execute_batch(SCHEMA_V1))?;
        database_error(transaction.pragma_update(None, "user_version", HISTORY_SCHEMA_VERSION))?;
    }
    database_error(transaction.commit())
}

fn migrate(connection: &mut Connection) -> Result<()> {
    let transaction = database_error(
        connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate),
    )?;
    let mut have = user_version(&transaction)?;
    refuse_newer(have)?;
    for (version, sql) in STEPS {
        if have < *version {
            database_error(transaction.execute_batch(sql))?;
            database_error(transaction.pragma_update(None, "user_version", *version))?;
            have = *version;
        }
    }
    database_error(transaction.commit())
}

impl HistoryDb {
    /// The schema version stored in the file.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message when the file cannot be read.
    pub fn schema_version(&self) -> Result<i64> {
        user_version(&self.connection)
    }

    /// Open `history.db`, making the file and its schema when there is none (the core is its only owner). The file is only readable by its
    /// owner: it holds who did what.
    ///
    /// # Errors
    /// `Refused` for a `SQLite` with the WAL-reset bug, for a file of a newer release, for a file that has tables but no version, and for a
    /// file that is not in WAL mode. `Failed` with the `SQLite` message when the file cannot be made, opened or read.
    pub fn open_or_create(path: &Path) -> Result<Self> {
        Self::open(path, true)
    }

    /// Open an existing `history.db` and migrate it. The file is never made.
    ///
    /// # Errors
    /// `Missing` when there is no file; otherwise as `open_or_create`.
    pub fn open_existing(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(Error::missing(format!(
                "no history database at {}",
                path.display()
            )));
        }
        Self::open(path, false)
    }

    fn open(path: &Path, create: bool) -> Result<Self> {
        check_sqlite(rusqlite::version_number(), rusqlite::version())?;
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        if create {
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        let mut connection = database_error(Connection::open_with_flags(path, flags))?;
        restrict_to_owner(path)?;
        database_error(connection.busy_timeout(BUSY_TIMEOUT))?;
        let fresh = is_empty_database(&connection)?;
        if fresh {
            // a new file starts in WAL mode; an existing one keeps what it has and is refused when that is not WAL
            database_error(connection.pragma_update(None, "journal_mode", "WAL"))?;
        }
        let mode = journal_mode(&connection)?;
        if mode != "wal" {
            return Err(Error::refused(format!(
                "history.db is not in WAL mode (journal mode {mode})"
            )));
        }
        database_error(connection.pragma_update(None, "synchronous", "NORMAL"))?;
        database_error(connection.pragma_update(None, "foreign_keys", "ON"))?;
        let have = user_version(&connection)?;
        refuse_newer(have)?;
        if have == 0 {
            if !fresh && !is_empty_database(&connection)? {
                return Err(Error::refused(
                    "history.db has tables but no schema version: this release does not touch it",
                ));
            }
            make_schema(&mut connection)?;
        } else {
            migrate(&mut connection)?;
        }
        Ok(Self { connection })
    }
}

#[cfg(unix)]
fn restrict_to_owner(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| Error::failed(format!("history.db: {error}")).because(error))
}

#[cfg(not(unix))]
fn restrict_to_owner(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::TempDir;
    use super::*;

    fn tables(db: &HistoryDb) -> Vec<String> {
        let mut statement = db
            .connection
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|name| name.unwrap())
            .collect()
    }

    #[test]
    fn makes_the_file_with_its_schema_in_wal_mode() {
        let dir = TempDir::new("history-make");
        let path = dir.0.join("history.db");
        let db = HistoryDb::open_or_create(&path).unwrap();
        assert_eq!(
            tables(&db),
            ["daily", "events", "jobs", "meta", "rollups", "stats"]
        );
        assert_eq!(
            user_version(&db.connection).unwrap(),
            HISTORY_SCHEMA_VERSION
        );
        assert_eq!(journal_mode(&db.connection).unwrap(), "wal");
        let count: i64 = db
            .connection
            .query_row("SELECT COUNT(*) FROM stats", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("history-mode");
        let path = dir.0.join("history.db");
        HistoryDb::open_or_create(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn opening_twice_keeps_what_is_in_it() {
        let dir = TempDir::new("history-twice");
        let path = dir.0.join("history.db");
        let db = HistoryDb::open_or_create(&path).unwrap();
        db.connection
            .execute("INSERT INTO events (time, kind) VALUES (1, 'job.done')", [])
            .unwrap();
        drop(db);
        let reopened = HistoryDb::open_or_create(&path).unwrap();
        let count: i64 = reopened
            .connection
            .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        let stats: i64 = reopened
            .connection
            .query_row("SELECT COUNT(*) FROM stats", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stats, 1);
    }

    #[test]
    fn an_event_id_is_never_reused() {
        let dir = TempDir::new("history-ids");
        let db = HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap();
        db.connection
            .execute(
                "INSERT INTO events (id, time, kind) VALUES (41, 1, 'a')",
                [],
            )
            .unwrap();
        db.connection.execute("DELETE FROM events", []).unwrap();
        db.connection
            .execute("INSERT INTO events (time, kind) VALUES (2, 'b')", [])
            .unwrap();
        let id: i64 = db
            .connection
            .query_row("SELECT id FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(id, 42);
    }

    #[test]
    fn an_unknown_event_class_is_refused_by_the_file() {
        let dir = TempDir::new("history-class");
        let db = HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap();
        let result = db.connection.execute(
            "INSERT INTO events (time, kind, class) VALUES (1, 'a', 'audit')",
            [],
        );
        assert!(result.is_err());
    }

    #[test]
    fn refuses_a_file_of_a_newer_release_and_leaves_it() {
        let dir = TempDir::new("history-newer");
        let path = dir.0.join("history.db");
        drop(HistoryDb::open_or_create(&path).unwrap());
        let connection = Connection::open(&path).unwrap();
        connection
            .pragma_update(None, "user_version", HISTORY_SCHEMA_VERSION + 1)
            .unwrap();
        drop(connection);
        for result in [
            HistoryDb::open_or_create(&path),
            HistoryDb::open_existing(&path),
        ] {
            match result {
                Err(Error::Refused(reason)) => assert!(reason.message().contains("newer release")),
                other => panic!("expected a refusal, got {other:?}"),
            }
        }
        let after = Connection::open(&path).unwrap();
        let have: i64 = after
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(have, HISTORY_SCHEMA_VERSION + 1);
    }

    #[test]
    fn refuses_a_file_with_tables_and_no_version() {
        let dir = TempDir::new("history-foreign");
        let path = dir.0.join("history.db");
        let connection = Connection::open(&path).unwrap();
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .unwrap();
        connection.execute_batch("CREATE TABLE other (x)").unwrap();
        drop(connection);
        assert!(matches!(
            HistoryDb::open_or_create(&path),
            Err(Error::Refused(_))
        ));
    }

    #[test]
    fn refuses_a_file_that_is_not_in_wal_mode() {
        let dir = TempDir::new("history-journal");
        let path = dir.0.join("history.db");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch("PRAGMA journal_mode=DELETE; CREATE TABLE other (x)")
            .unwrap();
        drop(connection);
        assert!(matches!(
            HistoryDb::open_or_create(&path),
            Err(Error::Refused(refusal)) if refusal.message().contains("WAL")
        ));
    }

    #[test]
    fn open_existing_never_makes_the_file() {
        let dir = TempDir::new("history-missing");
        let path = dir.0.join("history.db");
        assert!(matches!(
            HistoryDb::open_existing(&path),
            Err(Error::Missing(_))
        ));
        assert!(!path.exists());
    }
}

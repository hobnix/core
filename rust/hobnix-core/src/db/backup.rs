//! A consistent copy of a database that is written to (hobnix/core#1340, ADR 0042 item 5): `VACUUM INTO` inside a read transaction, so the
//! copy is the state of one moment, never half of a write, and writers are not stopped. Copying the files of a WAL database while it is written
//! can give a copy that is not a database. The copy is checked (`integrity_check`), made private (0600) and gets its name only when it is whole.

use super::database_error;
use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::Duration;

const BUSY_TIMEOUT: Duration = Duration::from_mins(1);

fn partial_name(destination: &Path) -> PathBuf {
    let mut name = destination.as_os_str().to_os_string();
    name.push(".partial");
    PathBuf::from(name)
}

/// The copy and the files a WAL database leaves beside it while it is open.
fn remove_partial(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        // a leftover that cannot be removed is found again by the next run, which stops at it
        std::fs::remove_file(PathBuf::from(name)).unwrap_or_default();
    }
}

/// Removes only what a closed WAL database leaves beside the finished copy: the copy itself stays.
fn remove_sidecars(path: &Path) {
    for suffix in ["-wal", "-shm"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        std::fs::remove_file(PathBuf::from(name)).unwrap_or_default();
    }
}

/// `VACUUM INTO` writes a file in the default journal mode; the databases of Hobnix are in WAL mode and refuse to open in another one, so the
/// copy gets the mode of the original (it is kept in the file).
fn keep_journal_mode(copy: &Path, mode: &str) -> Result<()> {
    if mode != "wal" {
        return Ok(());
    }
    let connection = database_error(Connection::open(copy))?;
    database_error(connection.pragma_update(None, "journal_mode", "WAL"))
}

fn check_whole(copy: &Path) -> Result<()> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = database_error(Connection::open_with_flags(copy, flags))?;
    let verdict: String =
        database_error(connection.query_row("PRAGMA integrity_check", [], |row| row.get(0)))?;
    if verdict == "ok" {
        return Ok(());
    }
    Err(Error::failed(format!(
        "the copy of the database is not whole: {verdict}"
    )))
}

#[cfg(unix)]
fn make_private(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| Error::failed(format!("{}: {error}", path.display())).because(error))
}

#[cfg(not(unix))]
fn make_private(_path: &Path) -> Result<()> {
    Ok(())
}

/// Writes a consistent copy of the database at `source` to `destination` (replacing a copy there) and returns its size in bytes.
///
/// # Errors
/// `Missing` when there is no `source`. `Failed` with the `SQLite` message when the database cannot be read, the copy cannot be written or
/// the copy does not pass `integrity_check`; no `destination` is made or changed then.
pub fn backup_database(source: &Path, destination: &Path) -> Result<u64> {
    if !source.is_file() {
        return Err(Error::missing(format!(
            "no database at {}",
            source.display()
        )));
    }
    let partial = partial_name(destination);
    remove_partial(&partial);
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = database_error(Connection::open_with_flags(source, flags))?;
    database_error(connection.busy_timeout(BUSY_TIMEOUT))?;
    let journal: String =
        database_error(connection.query_row("PRAGMA journal_mode", [], |row| row.get(0)))?;
    let made = database_error(connection.execute("VACUUM INTO ?1", [partial.to_string_lossy()]));
    drop(connection);
    let finished = made
        .map(drop)
        .and_then(|()| keep_journal_mode(&partial, &journal))
        .and_then(|()| check_whole(&partial))
        .and_then(|()| make_private(&partial));
    remove_sidecars(&partial);
    if let Err(error) = finished {
        remove_partial(&partial);
        return Err(error);
    }
    std::fs::rename(&partial, destination).map_err(|error| {
        remove_partial(&partial);
        Error::failed(format!("{}: {error}", destination.display())).because(error)
    })?;
    std::fs::metadata(destination)
        .map(|meta| meta.len())
        .map_err(|error| {
            Error::failed(format!("{}: {error}", destination.display())).because(error)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::history::HistoryDb;
    use crate::db::tests::TempDir;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn ids(path: &Path) -> Vec<i64> {
        let connection = Connection::open(path).expect("open");
        let mut statement = connection
            .prepare("SELECT id FROM events ORDER BY id")
            .expect("prepare");
        statement
            .query_map([], |row| row.get(0))
            .expect("query")
            .map(|id| id.expect("id"))
            .collect()
    }

    #[test]
    fn the_copy_has_the_same_rows_and_opens_as_a_history_database() {
        let dir = TempDir::new("backup-copy");
        let source = dir.0.join("history.db");
        drop(HistoryDb::open_or_create(&source).unwrap());
        let writer = Connection::open(&source).unwrap();
        for id in 1..=5 {
            writer
                .execute(
                    "INSERT INTO events (id, time, kind) VALUES (?1, 1, 'a')",
                    [id],
                )
                .unwrap();
        }
        let copy = dir.0.join("copy").join("history.db");
        std::fs::create_dir(dir.0.join("copy")).unwrap();
        let bytes = backup_database(&source, &copy).unwrap();
        assert!(bytes > 0);
        assert_eq!(ids(&copy), [1, 2, 3, 4, 5]);
        assert!(HistoryDb::open_existing(&copy).is_ok());
        assert!(!partial_name(&copy).exists());
    }

    #[cfg(unix)]
    #[test]
    fn the_copy_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("backup-mode");
        let source = dir.0.join("history.db");
        drop(HistoryDb::open_or_create(&source).unwrap());
        let copy = dir.0.join("copy.db");
        backup_database(&source, &copy).unwrap();
        assert_eq!(
            std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn a_missing_source_is_missing_and_nothing_is_made() {
        let dir = TempDir::new("backup-missing");
        let copy = dir.0.join("copy.db");
        let result = backup_database(&dir.0.join("none.db"), &copy);
        assert!(matches!(result, Err(Error::Missing(_))));
        assert!(!copy.exists());
    }

    #[test]
    fn a_source_that_is_no_database_makes_no_copy() {
        let dir = TempDir::new("backup-garbage");
        let source = dir.0.join("history.db");
        std::fs::write(&source, "this is not a database, just text of some length").unwrap();
        let copy = dir.0.join("copy.db");
        assert!(backup_database(&source, &copy).is_err());
        assert!(!copy.exists());
        assert!(!partial_name(&copy).exists());
    }

    #[test]
    fn a_copy_taken_while_events_are_written_is_whole_every_time() {
        let dir = TempDir::new("backup-busy");
        let source = dir.0.join("history.db");
        drop(HistoryDb::open_or_create(&source).unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let writer_stop = Arc::clone(&stop);
        let writer_path = source.clone();
        let writer = std::thread::spawn(move || {
            let connection = Connection::open(&writer_path).expect("writer");
            connection
                .busy_timeout(Duration::from_secs(30))
                .expect("busy");
            let mut next = 1_i64;
            while !writer_stop.load(Ordering::Relaxed) {
                connection
                    .execute(
                        "INSERT INTO events (id, time, kind) VALUES (?1, 1, 'busy')",
                        [next],
                    )
                    .expect("insert");
                next += 1;
            }
        });
        let mut sizes = Vec::new();
        for round in 0..6 {
            let copy = dir.0.join(format!("copy-{round}.db"));
            backup_database(&source, &copy).unwrap();
            let rows = ids(&copy);
            // the state of one moment: no gap, no half row
            let expected: Vec<i64> = (1..=i64::try_from(rows.len()).unwrap()).collect();
            assert_eq!(rows, expected, "round {round}");
            sizes.push(rows.len());
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::Relaxed);
        writer.join().expect("writer ends");
        assert!(sizes.last() >= sizes.first(), "{sizes:?}");
    }
}

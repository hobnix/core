//! Putting a saved copy of `state.db` or `history.db` back as the live database (hobnix/core#1340, ADR 0042 item 5). The copy is the one
//! `backup_database` made. It is checked first (whole, WAL mode, the right tables and a schema this release knows), nobody may have the live file
//! open, and the live file is not deleted: it is moved to `<name>.before-restore-<time>`. Nothing here stops the services; the command does that.

use super::database_error;
use crate::db::SCHEMA_VERSION;
use crate::db::history::HISTORY_SCHEMA_VERSION;
use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Which database a copy is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `state.db`: the measurements.
    State,
    /// `history.db`: events, job records and their totals.
    History,
}

impl Kind {
    fn tables(self) -> &'static [&'static str] {
        match self {
            Self::State => &["disks", "events"],
            Self::History => &["events", "jobs", "daily"],
        }
    }

    fn newest_schema(self) -> i64 {
        match self {
            Self::State => SCHEMA_VERSION,
            Self::History => HISTORY_SCHEMA_VERSION,
        }
    }
}

/// What a restore did.
#[derive(Debug, PartialEq, Eq)]
pub struct Restored {
    /// The size of the new live file.
    pub bytes: u64,
    /// Where the file it replaced went; none when there was none.
    pub aside: Option<PathBuf>,
}

fn named(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn refuse(reason: String) -> Error {
    Error::refused(reason)
}

fn io_error(path: &Path, error: std::io::Error) -> Error {
    Error::failed(format!("{}: {error}", path.display())).because(error)
}

/// The copy must be a database of this release that the services can open: whole, in WAL mode, with its tables, of a known schema.
fn check_copy(kind: Kind, copy: &Path) -> Result<()> {
    if !copy.is_file() {
        return Err(Error::missing(format!("no copy at {}", copy.display())));
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = database_error(Connection::open_with_flags(copy, flags))?;
    let verdict: String =
        database_error(connection.query_row("PRAGMA integrity_check", [], |row| row.get(0)))?;
    if verdict != "ok" {
        return Err(refuse(format!("the copy is not whole: {verdict}")));
    }
    let journal: String =
        database_error(connection.query_row("PRAGMA journal_mode", [], |row| row.get(0)))?;
    if journal != "wal" {
        return Err(refuse(format!(
            "the copy is not in WAL mode (journal mode {journal})"
        )));
    }
    let version: i64 =
        database_error(connection.query_row("PRAGMA user_version", [], |row| row.get(0)))?;
    if version < 1 || version > kind.newest_schema() {
        return Err(refuse(format!(
            "the copy has schema version {version}, this release knows 1 to {}: it is another database or of a newer release",
            kind.newest_schema()
        )));
    }
    for table in kind.tables() {
        let there: bool = database_error(connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [table],
            |row| row.get(0),
        ))?;
        if !there {
            return Err(refuse(format!(
                "the copy has no table {table}: it is not this database"
            )));
        }
    }
    Ok(())
}

/// Nobody else may have the live file open (a service would go on writing to the file that is moved away). Takes the file for itself,
/// writes what is in its log into it and lets it go: a database closed this way leaves no `-wal` and no `-shm` file.
fn quiet_down(live: &Path) -> Result<()> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = database_error(Connection::open_with_flags(live, flags))?;
    database_error(connection.busy_timeout(Duration::ZERO))?;
    let busy = |error: rusqlite::Error| {
        refuse(format!(
            "{} is in use ({error}): stop hobnixd and hs-web first",
            live.display()
        ))
    };
    connection
        .pragma_update(None, "locking_mode", "EXCLUSIVE")
        .map_err(busy)?;
    connection
        .execute_batch("BEGIN EXCLUSIVE; COMMIT;")
        .map_err(busy)?;
    connection
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .map_err(busy)?;
    drop(connection);
    Ok(())
}

/// Puts `copy` in the place of `live`: the live file, when there is one, becomes `<live>.before-restore-<now>`.
///
/// # Errors
/// `Missing` when there is no copy. `Refused` when the copy is not a whole database of this release, or the live file is in use.
/// `Failed` when a file cannot be written or moved; the live file is where it was then.
pub fn restore_database(kind: Kind, copy: &Path, live: &Path, now: i64) -> Result<Restored> {
    check_copy(kind, copy)?;
    let staged = named(live, ".restoring");
    fs::remove_file(&staged).unwrap_or_default();
    fs::copy(copy, &staged).map_err(|error| io_error(&staged, error))?;
    let finish = || -> Result<Restored> {
        make_private(&staged)?;
        fs::File::open(&staged)
            .and_then(|file| file.sync_all())
            .map_err(|error| io_error(&staged, error))?;
        check_copy(kind, &staged)?;
        let aside = if live.is_file() {
            quiet_down(live)?;
            let moved = named(live, &format!(".before-restore-{now}"));
            fs::rename(live, &moved).map_err(|error| io_error(live, error))?;
            Some(moved)
        } else {
            None
        };
        if let Err(error) = fs::rename(&staged, live) {
            // the old file goes back where it was
            if let Some(moved) = &aside {
                fs::rename(moved, live).unwrap_or_default();
            }
            return Err(io_error(live, error));
        }
        let bytes = fs::metadata(live)
            .map(|meta| meta.len())
            .map_err(|error| io_error(live, error))?;
        Ok(Restored { bytes, aside })
    };
    let result = finish();
    if result.is_err() {
        fs::remove_file(&staged).unwrap_or_default();
    }
    result
}

#[cfg(unix)]
fn make_private(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| io_error(path, error))
}

#[cfg(not(unix))]
fn make_private(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::backup::backup_database;
    use crate::db::history::HistoryDb;
    use crate::db::tests::{TempDir, make};

    const NOW: i64 = 1_800_000_000;

    fn history_with(path: &Path, ids: &[i64]) {
        drop(HistoryDb::open_or_create(path).unwrap());
        let connection = Connection::open(path).unwrap();
        for id in ids {
            connection
                .execute(
                    "INSERT INTO events (id, time, kind) VALUES (?1, 1, 'a')",
                    [id],
                )
                .unwrap();
        }
    }

    fn ids(path: &Path) -> Vec<i64> {
        let connection = Connection::open(path).unwrap();
        let mut statement = connection
            .prepare("SELECT id FROM events ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|id| id.unwrap())
            .collect()
    }

    /// A saved copy with the ids 1 to 5 and a live file with 1 to 3.
    fn setup(dir: &TempDir) -> (PathBuf, PathBuf) {
        let source = dir.0.join("source.db");
        history_with(&source, &[1, 2, 3, 4, 5]);
        let copy = dir.0.join("copy.db");
        backup_database(&source, &copy).unwrap();
        let live = dir.0.join("history.db");
        history_with(&live, &[1, 2, 3]);
        (copy, live)
    }

    #[test]
    fn the_copy_takes_the_place_of_the_live_file_and_the_old_one_is_kept() {
        let dir = TempDir::new("restore-swap");
        let (copy, live) = setup(&dir);
        let done = restore_database(Kind::History, &copy, &live, NOW).unwrap();
        assert_eq!(ids(&live), [1, 2, 3, 4, 5]);
        let aside = done.aside.expect("the old file");
        assert!(aside.ends_with(format!("history.db.before-restore-{NOW}")));
        assert_eq!(ids(&aside), [1, 2, 3]);
        assert!(done.bytes > 0);
        assert!(HistoryDb::open_existing(&live).is_ok());
        assert!(!named(&live, ".restoring").exists());
        assert!(!named(&live, "-wal").exists() && !named(&live, "-shm").exists());
    }

    #[test]
    fn on_a_new_server_there_is_nothing_to_keep() {
        let dir = TempDir::new("restore-fresh");
        let (copy, live) = setup(&dir);
        fs::remove_file(&live).unwrap();
        let done = restore_database(Kind::History, &copy, &live, NOW).unwrap();
        assert_eq!(done.aside, None);
        assert_eq!(ids(&live), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_copy_that_is_not_whole_is_refused_and_the_live_file_stays() {
        let dir = TempDir::new("restore-garbage");
        let (_, live) = setup(&dir);
        let garbage = dir.0.join("garbage.db");
        fs::write(&garbage, "this is not a database, only text of some length").unwrap();
        assert!(restore_database(Kind::History, &garbage, &live, NOW).is_err());
        assert_eq!(ids(&live), [1, 2, 3]);
        assert!(!named(&live, ".restoring").exists());
    }

    #[test]
    fn a_copy_of_the_other_database_or_a_newer_release_is_refused() {
        let dir = TempDir::new("restore-wrong");
        let (copy, live) = setup(&dir);
        // a history copy is no state database: no table `disks`, schema 1
        assert!(matches!(
            restore_database(Kind::State, &copy, &live, NOW),
            Err(Error::Refused(_))
        ));
        // a state database as history: schema 2 is newer than 1
        let state = dir.0.join("state-copy.db");
        make(&state, "WAL", "CREATE TABLE disks (serial TEXT);");
        assert!(matches!(
            restore_database(Kind::History, &state, &live, NOW),
            Err(Error::Refused(_))
        ));
        let newer = dir.0.join("newer.db");
        history_with(&newer, &[1]);
        Connection::open(&newer)
            .unwrap()
            .pragma_update(None, "user_version", HISTORY_SCHEMA_VERSION + 1)
            .unwrap();
        assert!(matches!(
            restore_database(Kind::History, &newer, &live, NOW),
            Err(Error::Refused(_))
        ));
        assert_eq!(ids(&live), [1, 2, 3]);
    }

    #[test]
    fn a_copy_that_is_not_in_wal_mode_is_refused() {
        let dir = TempDir::new("restore-journal");
        let (_, live) = setup(&dir);
        let plain = dir.0.join("plain.db");
        history_with(&plain, &[1]);
        Connection::open(&plain)
            .unwrap()
            .execute_batch("PRAGMA journal_mode=DELETE")
            .unwrap();
        let result = restore_database(Kind::History, &plain, &live, NOW);
        assert!(
            matches!(&result, Err(Error::Refused(refusal)) if refusal.message().contains("WAL")),
            "{result:?}"
        );
    }

    #[test]
    fn a_live_file_that_is_open_elsewhere_is_refused_and_nothing_moves() {
        let dir = TempDir::new("restore-busy");
        let (copy, live) = setup(&dir);
        let service = Connection::open(&live).unwrap();
        service
            .query_row("SELECT COUNT(*) FROM events", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap();
        let result = restore_database(Kind::History, &copy, &live, NOW);
        assert!(
            matches!(&result, Err(Error::Refused(refusal)) if refusal.message().contains("in use")),
            "{result:?}"
        );
        assert_eq!(ids(&live), [1, 2, 3]);
        assert!(!named(&live, &format!(".before-restore-{NOW}")).exists());
        drop(service);
    }

    #[test]
    fn a_missing_copy_is_missing() {
        let dir = TempDir::new("restore-nocopy");
        let live = dir.0.join("history.db");
        let result = restore_database(Kind::History, &dir.0.join("none.db"), &live, NOW);
        assert!(matches!(result, Err(Error::Missing(_))));
    }
}

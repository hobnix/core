//! What `hs history status` shows: which file holds the event log, how many events each file has, and where the move stopped. Reads only:
//! no file is made and nothing is written.

use super::moving::open_state_read_only;
use crate::db::database_error;
use crate::db::history_store::{EventStore, HistoryPaths, event_store};
use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::time::Duration;

/// The events of one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventLog {
    /// How many rows.
    pub count: i64,
    /// The highest id; none when there is no row.
    pub newest: Option<i64>,
}

/// The answer of `status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The setting `historyStore`.
    pub store: EventStore,
    /// The log in `state.db`; none when there is no file.
    pub state: Option<EventLog>,
    /// The log in `history.db`; none when there is no file.
    pub history: Option<EventLog>,
    /// The highest `state.db` id that was copied; none when no move ran.
    pub moved_up_to: Option<i64>,
    /// How many job rows `history.db` has; none when there is no file.
    pub jobs: Option<i64>,
}

fn event_log(connection: &Connection) -> Result<EventLog> {
    let (count, newest): (i64, Option<i64>) = database_error(connection.query_row(
        "SELECT COUNT(*), MAX(id) FROM events",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ))?;
    Ok(EventLog { count, newest })
}

fn history_read_only(path: &std::path::Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = database_error(Connection::open_with_flags(path, flags))?;
    database_error(connection.busy_timeout(Duration::from_secs(5)))?;
    database_error(connection.pragma_update(None, "query_only", 1))?;
    Ok(connection)
}

/// Reads the setting and both files.
///
/// # Errors
/// `Refused` for a setting that is neither `state` nor `history`. `Failed` with the `SQLite` message when a file cannot be read.
pub fn status(paths: &HistoryPaths) -> Result<Status> {
    let store = event_store(&paths.settings_dir)?;
    let state = if paths.state_db.is_file() {
        Some(event_log(&open_state_read_only(&paths.state_db)?)?)
    } else {
        None
    };
    let (history, moved_up_to, jobs) = if paths.history_db.is_file() {
        let connection = history_read_only(&paths.history_db)?;
        let moved: Option<String> = database_error(
            connection
                .query_row(
                    "SELECT value FROM meta WHERE key = 'events_moved_up_to'",
                    [],
                    |row| row.get(0),
                )
                .optional(),
        )?;
        let moved = moved
            .map(|text| {
                text.parse::<i64>().map_err(|error| {
                    Error::refused("history.db: events_moved_up_to is not a number").because(error)
                })
            })
            .transpose()?;
        let jobs: i64 =
            database_error(
                connection.query_row("SELECT COUNT(*) FROM jobs", [], |row| row.get(0)),
            )?;
        (Some(event_log(&connection)?), moved, Some(jobs))
    } else {
        (None, None, None)
    };
    Ok(Status {
        store,
        state,
        history,
        moved_up_to,
        jobs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::history::HistoryDb;
    use crate::db::tests::{TempDir, make};

    fn paths(dir: &TempDir) -> HistoryPaths {
        std::fs::create_dir_all(dir.0.join("settings")).expect("settings");
        HistoryPaths {
            settings_dir: dir.0.join("settings"),
            state_db: dir.0.join("state.db"),
            history_db: dir.0.join("history.db"),
            jobs_dir: dir.0.join("jobs"),
        }
    }

    #[test]
    fn without_files_there_is_nothing_and_nothing_is_made() {
        let dir = TempDir::new("status-none");
        let answer = status(&paths(&dir)).unwrap();
        assert_eq!(
            answer,
            Status {
                store: EventStore::State,
                state: None,
                history: None,
                moved_up_to: None,
                jobs: None
            }
        );
        assert!(!dir.0.join("history.db").exists());
    }

    #[test]
    fn after_a_move_both_files_and_the_boundary_are_shown() {
        let dir = TempDir::new("status-moved");
        let paths = paths(&dir);
        make(&paths.state_db, "WAL", "");
        Connection::open(&paths.state_db)
            .unwrap()
            .execute_batch("INSERT INTO events (id, time, kind) VALUES (4, 1, 'a'), (9, 2, 'b')")
            .unwrap();
        let mut history = HistoryDb::open_or_create(&paths.history_db).unwrap();
        history.move_events_from(&paths.state_db).unwrap();
        let answer = status(&paths).unwrap();
        let both = EventLog {
            count: 2,
            newest: Some(9),
        };
        assert_eq!(answer.state, Some(both));
        assert_eq!(answer.history, Some(both));
        assert_eq!(answer.moved_up_to, Some(9));
        assert_eq!(answer.jobs, Some(0));
    }

    #[test]
    fn a_setting_that_is_neither_value_is_refused() {
        let dir = TempDir::new("status-bad");
        let paths = paths(&dir);
        std::fs::write(paths.settings_dir.join("historyStore"), "both").unwrap();
        assert!(matches!(status(&paths), Err(Error::Refused(_))));
    }
}

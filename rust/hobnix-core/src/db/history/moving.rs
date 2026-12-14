//! The move of events from `state.db` into `history.db` and the way back (hobnix/core#1340, ADR 0042 items 3c and 4). The ids are kept and an
//! id is never reused. The move copies and never deletes: `state.db` keeps its rows until the release after the move. Nothing here changes
//! which file an event is written to; that is the setting of a later step.

use super::HistoryDb;
use crate::db::{StateDb, database_error};
use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use std::path::Path;
use std::time::Duration;

/// Rows copied in one transaction.
const BATCH: i64 = 1000;

/// `meta` key: the highest `state.db` event id already copied. Rows of `history.db` above it were written after the move.
const MOVED_UP_TO: &str = "events_moved_up_to";

const BUSY_TIMEOUT: Duration = Duration::from_secs(30);

const COLUMNS: &str = "id, time, kind, subject, text, source, level, payload, v";

struct EventRow {
    id: i64,
    time: i64,
    kind: String,
    subject: Option<String>,
    text: Option<String>,
    source: String,
    level: String,
    payload: Option<String>,
    version: i64,
}

impl EventRow {
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            time: row.get(1)?,
            kind: row.get(2)?,
            subject: row.get(3)?,
            text: row.get(4)?,
            source: row.get(5)?,
            level: row.get(6)?,
            payload: row.get(7)?,
            version: row.get(8)?,
        })
    }

    /// Does nothing when the id is there already, so a move that was cut off and started again adds no row twice.
    fn insert(&self, transaction: &Transaction<'_>) -> rusqlite::Result<usize> {
        transaction.execute(
            &format!("INSERT OR IGNORE INTO events ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"),
            params![
                self.id,
                self.time,
                self.kind,
                self.subject,
                self.text,
                self.source,
                self.level,
                self.payload,
                self.version
            ],
        )
    }
}

fn rows_after(connection: &Connection, id: i64) -> Result<Vec<EventRow>> {
    let mut statement = database_error(connection.prepare(&format!(
        "SELECT {COLUMNS} FROM events WHERE id > ?1 ORDER BY id LIMIT ?2"
    )))?;
    let rows = database_error(statement.query_map(params![id, BATCH], EventRow::read))?;
    rows.map(database_error).collect()
}

fn sequence(connection: &Connection) -> Result<Option<i64>> {
    database_error(
        connection
            .query_row(
                "SELECT seq FROM sqlite_sequence WHERE name = 'events'",
                [],
                |row| row.get(0),
            )
            .optional(),
    )
}

/// Makes the next id of `events` at least `seq + 1`: ids that were given out and deleted are not given again.
fn raise_sequence(transaction: &Transaction<'_>, seq: i64) -> Result<()> {
    match sequence(transaction)? {
        Some(have) if have >= seq => Ok(()),
        Some(_) => database_error(
            transaction
                .execute(
                    "UPDATE sqlite_sequence SET seq = ?1 WHERE name = 'events'",
                    [seq],
                )
                .map(drop),
        ),
        None => database_error(
            transaction
                .execute(
                    "INSERT INTO sqlite_sequence (name, seq) VALUES ('events', ?1)",
                    [seq],
                )
                .map(drop),
        ),
    }
}

pub(super) fn open_state_read_only(path: &Path) -> Result<Connection> {
    if !path.is_file() {
        return Err(Error::missing(format!(
            "no state database at {}",
            path.display()
        )));
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = database_error(Connection::open_with_flags(path, flags))?;
    database_error(connection.busy_timeout(BUSY_TIMEOUT))?;
    database_error(connection.pragma_update(None, "query_only", 1))?;
    Ok(connection)
}

impl HistoryDb {
    /// The highest `state.db` event id that was copied, `None` when no move ran.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message when the file cannot be read, or `Refused` when the stored number is not a number.
    pub fn events_moved_up_to(&self) -> Result<Option<i64>> {
        let text: Option<String> = database_error(
            self.connection
                .query_row(
                    "SELECT value FROM meta WHERE key = ?1",
                    [MOVED_UP_TO],
                    |row| row.get(0),
                )
                .optional(),
        )?;
        text.map(|text| {
            text.parse().map_err(|error: std::num::ParseIntError| {
                Error::refused(format!("history.db: {MOVED_UP_TO} is not a number: {text}"))
                    .because(error)
            })
        })
        .transpose()
    }

    /// Copies the events of the state database at `state_path` that are not copied yet, with their ids, in batches of one transaction each,
    /// and carries the id counter over. A move that was cut off continues where it stopped; a finished one copies nothing. `state.db` is
    /// opened read-only and keeps all its rows. Returns the number of rows copied now.
    ///
    /// # Errors
    /// `Missing` when there is no state database. `Failed` with the `SQLite` message when a file cannot be read or written.
    pub fn move_events_from(&mut self, state_path: &Path) -> Result<u64> {
        let source = open_state_read_only(state_path)?;
        let mut copied = 0;
        loop {
            let from = self.events_moved_up_to()?.unwrap_or(0);
            let batch = rows_after(&source, from)?;
            let Some(last) = batch.last().map(|row| row.id) else {
                break;
            };
            let transaction = database_error(self.connection.transaction())?;
            for row in &batch {
                copied += u64::try_from(database_error(row.insert(&transaction))?).unwrap_or(0);
            }
            database_error(transaction.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![MOVED_UP_TO, last.to_string()],
            ))?;
            database_error(transaction.commit())?;
        }
        self.carry_sequence(&source)?;
        Ok(copied)
    }

    /// The counter of the state database may be above its highest id (the newest rows were deleted); an id that was given out is not given
    /// again. Also marks an empty source as moved, so that the way back knows a move ran.
    fn carry_sequence(&mut self, source: &Connection) -> Result<()> {
        let transaction = database_error(self.connection.transaction())?;
        if let Some(seq) = sequence(source)? {
            raise_sequence(&transaction, seq)?;
        }
        database_error(transaction.execute(
            "INSERT INTO meta (key, value) VALUES (?1, '0') ON CONFLICT (key) DO NOTHING",
            [MOVED_UP_TO],
        ))?;
        database_error(transaction.commit())
    }

    /// The way back: copies the events that were written to `history.db` after the move into `state`, with their ids, and carries the counter
    /// over. A row that is there already is not copied twice. `history.db` is not changed. Returns the number of rows copied.
    ///
    /// # Errors
    /// `Refused` when no move ran (the boundary is not known). `Failed` with the `SQLite` message when a file cannot be read or written.
    pub fn move_events_back_to(&self, state: &mut StateDb) -> Result<u64> {
        let Some(mut from) = self.events_moved_up_to()? else {
            return Err(Error::refused(
                "no move of events ran: there is nothing to give back",
            ));
        };
        let transaction = database_error(
            state
                .connection
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate),
        )?;
        let mut copied = 0;
        loop {
            let batch = rows_after(&self.connection, from)?;
            let Some(last) = batch.last().map(|row| row.id) else {
                break;
            };
            for row in &batch {
                copied += u64::try_from(database_error(row.insert(&transaction))?).unwrap_or(0);
            }
            from = last;
        }
        if let Some(seq) = sequence(&self.connection)? {
            raise_sequence(&transaction, seq)?;
        }
        database_error(transaction.commit())?;
        Ok(copied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::{TempDir, make};

    fn state_with(dir: &TempDir, rows: &[i64]) -> std::path::PathBuf {
        let path = dir.0.join("state.db");
        make(&path, "WAL", "");
        let connection = Connection::open(&path).unwrap();
        for id in rows {
            connection.execute(
                "INSERT INTO events (id, time, kind, subject, text, payload) VALUES (?1, ?1 * 10, 'job.done', 's', 'x', '{\"a\":1}')",
                [id],
            )
            .unwrap();
        }
        path
    }

    fn ids(connection: &Connection) -> Vec<i64> {
        let mut statement = connection
            .prepare("SELECT id FROM events ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|id| id.unwrap())
            .collect()
    }

    fn new_history(dir: &TempDir) -> HistoryDb {
        HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap()
    }

    #[test]
    fn copies_rows_with_their_ids_and_columns_and_leaves_the_source() {
        let dir = TempDir::new("move-copy");
        let state = state_with(&dir, &[1, 2, 5, 9]);
        let mut history = new_history(&dir);
        assert_eq!(history.move_events_from(&state).unwrap(), 4);
        assert_eq!(ids(&history.connection), [1, 2, 5, 9]);
        let (time, kind, payload): (i64, String, String) = history
            .connection
            .query_row(
                "SELECT time, kind, payload FROM events WHERE id = 5",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (time, kind.as_str(), payload.as_str()),
            (50, "job.done", "{\"a\":1}")
        );
        assert_eq!(history.events_moved_up_to().unwrap(), Some(9));
        assert_eq!(ids(&Connection::open(&state).unwrap()), [1, 2, 5, 9]);
    }

    #[test]
    fn a_second_run_copies_nothing_and_a_new_row_is_added() {
        let dir = TempDir::new("move-twice");
        let state = state_with(&dir, &[1, 2]);
        let mut history = new_history(&dir);
        history.move_events_from(&state).unwrap();
        assert_eq!(history.move_events_from(&state).unwrap(), 0);
        Connection::open(&state)
            .unwrap()
            .execute("INSERT INTO events (id, time, kind) VALUES (3, 1, 'k')", [])
            .unwrap();
        assert_eq!(history.move_events_from(&state).unwrap(), 1);
        assert_eq!(ids(&history.connection), [1, 2, 3]);
    }

    #[test]
    fn many_rows_take_several_batches_and_all_arrive() {
        let dir = TempDir::new("move-batches");
        let rows: Vec<i64> = (1..=2500).collect();
        let state = state_with(&dir, &rows);
        let mut history = new_history(&dir);
        assert_eq!(history.move_events_from(&state).unwrap(), 2500);
        assert_eq!(ids(&history.connection), rows);
    }

    #[test]
    fn a_move_that_was_cut_off_continues_without_a_second_copy() {
        let dir = TempDir::new("move-resume");
        let state = state_with(&dir, &[1, 2, 3, 4]);
        let mut history = new_history(&dir);
        // what a crash after the first transaction leaves: rows 1 and 2 are copied, the boundary says so
        history
            .connection
            .execute_batch(
                "INSERT INTO events (id, time, kind) VALUES (1, 10, 'job.done'), (2, 20, 'job.done');
                 INSERT INTO meta (key, value) VALUES ('events_moved_up_to', '2');",
            )
            .unwrap();
        assert_eq!(history.move_events_from(&state).unwrap(), 2);
        assert_eq!(ids(&history.connection), [1, 2, 3, 4]);
    }

    #[test]
    fn an_id_that_was_given_out_and_deleted_is_not_given_again() {
        let dir = TempDir::new("move-sequence");
        let state = state_with(&dir, &[1, 2, 3]);
        Connection::open(&state)
            .unwrap()
            .execute("DELETE FROM events WHERE id = 3", [])
            .unwrap();
        let mut history = new_history(&dir);
        history.move_events_from(&state).unwrap();
        history
            .connection
            .execute("INSERT INTO events (time, kind) VALUES (1, 'new')", [])
            .unwrap();
        assert_eq!(ids(&history.connection), [1, 2, 4]);
    }

    #[test]
    fn an_empty_state_database_still_counts_as_moved() {
        let dir = TempDir::new("move-empty");
        let state = state_with(&dir, &[]);
        let mut history = new_history(&dir);
        assert_eq!(history.move_events_from(&state).unwrap(), 0);
        assert_eq!(history.events_moved_up_to().unwrap(), Some(0));
    }

    #[test]
    fn a_missing_state_database_is_missing_and_nothing_is_marked() {
        let dir = TempDir::new("move-nostate");
        let mut history = new_history(&dir);
        let result = history.move_events_from(&dir.0.join("state.db"));
        assert!(matches!(result, Err(Error::Missing(_))));
        assert_eq!(history.events_moved_up_to().unwrap(), None);
    }

    #[test]
    fn the_way_back_gives_the_rows_written_after_the_move_with_their_ids() {
        let dir = TempDir::new("move-back");
        let state_path = state_with(&dir, &[1, 2, 3]);
        let mut history = new_history(&dir);
        history.move_events_from(&state_path).unwrap();
        history
            .connection
            .execute_batch(
                "INSERT INTO events (time, kind) VALUES (100, 'after.1');
                 INSERT INTO events (time, kind) VALUES (101, 'after.2');",
            )
            .unwrap();
        let mut state = StateDb::open_rw(&state_path).unwrap();
        assert_eq!(history.move_events_back_to(&mut state).unwrap(), 2);
        assert_eq!(history.move_events_back_to(&mut state).unwrap(), 0);
        drop(state);
        let back = Connection::open(&state_path).unwrap();
        assert_eq!(ids(&back), [1, 2, 3, 4, 5]);
        back.execute("INSERT INTO events (time, kind) VALUES (1, 'next')", [])
            .unwrap();
        assert_eq!(ids(&back), [1, 2, 3, 4, 5, 6]);
        let kind: String = back
            .query_row("SELECT kind FROM events WHERE id = 5", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kind, "after.2");
    }

    #[test]
    fn the_way_back_without_a_move_is_refused_and_writes_nothing() {
        let dir = TempDir::new("move-back-none");
        let state_path = state_with(&dir, &[1]);
        let history = new_history(&dir);
        let mut state = StateDb::open_rw(&state_path).unwrap();
        assert!(matches!(
            history.move_events_back_to(&mut state),
            Err(Error::Refused(_))
        ));
        drop(state);
        assert_eq!(ids(&Connection::open(&state_path).unwrap()), [1]);
    }

    #[test]
    fn a_move_and_the_way_back_leave_the_old_rows_as_they_were() {
        let dir = TempDir::new("move-roundtrip");
        let state_path = state_with(&dir, &[1, 2, 7]);
        let before = dump(&Connection::open(&state_path).unwrap());
        let mut history = new_history(&dir);
        history.move_events_from(&state_path).unwrap();
        let mut state = StateDb::open_rw(&state_path).unwrap();
        assert_eq!(history.move_events_back_to(&mut state).unwrap(), 0);
        drop(state);
        assert_eq!(dump(&Connection::open(&state_path).unwrap()), before);
    }

    fn dump(connection: &Connection) -> Vec<String> {
        let mut statement = connection
            .prepare("SELECT id || '|' || time || '|' || kind || '|' || ifnull(payload, '-') FROM events ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|line| line.unwrap())
            .collect()
    }
}

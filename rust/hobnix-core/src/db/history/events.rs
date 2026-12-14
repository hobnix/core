//! Writing one event row into `history.db` (hobnix/core#1340, ADR 0042). The writer behind `historyStore = history`. It refuses to write
//! before the move of the old events ran: new ids would start at 1 and clash with the ids the old rows keep.

use super::HistoryDb;
use crate::db::database_error;
use crate::{Error, Result};

/// How long a row is kept (plan 6.2). The class is stored on the row when it is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventClass {
    /// No age limit.
    Important,
    /// One year.
    Normal,
    /// Seven days.
    Ephemeral,
    /// Raw statistics, 35 days.
    Metric,
}

impl EventClass {
    fn as_str(self) -> &'static str {
        match self {
            Self::Important => "important",
            Self::Normal => "normal",
            Self::Ephemeral => "ephemeral",
            Self::Metric => "metric",
        }
    }
}

/// One event in its stored form.
#[derive(Debug, Clone)]
pub struct NewEvent<'a> {
    /// Seconds since 1970.
    pub time: i64,
    /// What stands before the first dot of the kind name.
    pub source: &'a str,
    /// The rest of the kind name.
    pub kind: &'a str,
    /// What it is about; may be empty.
    pub subject: &'a str,
    /// The line a person reads; may be empty.
    pub text: &'a str,
    /// `info`, `warn` or `error`.
    pub level: &'a str,
    /// A JSON object, or none.
    pub payload: Option<&'a str>,
    /// How long the row is kept.
    pub class: EventClass,
}

impl HistoryDb {
    /// Writes the event and returns its id. Nothing is removed: retention is a later step.
    ///
    /// # Errors
    /// `Refused` when the events of `state.db` were not moved first. `Failed` with the `SQLite` message when the insert fails.
    pub fn insert_event(&mut self, event: &NewEvent<'_>) -> Result<i64> {
        if self.events_moved_up_to()?.is_none() {
            return Err(Error::refused(
                "history.db has no moved events yet: move the old events before the log is written there",
            ));
        }
        database_error(self.connection.execute(
            "INSERT INTO events (time, kind, subject, text, source, level, payload, class) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                event.time,
                event.kind,
                event.subject,
                event.text,
                event.source,
                event.level,
                event.payload,
                event.class.as_str()
            ],
        ))?;
        Ok(self.connection.last_insert_rowid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::{TempDir, make};
    use rusqlite::Connection;

    fn event(kind: &str, class: EventClass) -> NewEvent<'_> {
        NewEvent {
            time: 5,
            source: "job",
            kind,
            subject: "s",
            text: "t",
            level: "info",
            payload: None,
            class,
        }
    }

    #[test]
    fn refused_before_the_move_and_nothing_is_written() {
        let dir = TempDir::new("hevent-refused");
        let mut history = HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap();
        let result = history.insert_event(&event("done", EventClass::Normal));
        assert!(matches!(result, Err(Error::Refused(_))));
        let rows: i64 = history
            .connection
            .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn after_the_move_new_ids_follow_the_old_ones_and_the_class_is_stored() {
        let dir = TempDir::new("hevent-after");
        let state = dir.0.join("state.db");
        make(&state, "WAL", "");
        let connection = Connection::open(&state).unwrap();
        connection.execute_batch("INSERT INTO events (id, time, kind) VALUES (7, 1, 'old'); DELETE FROM events WHERE id = 7; INSERT INTO events (id, time, kind) VALUES (3, 1, 'old');")
            .unwrap();
        drop(connection);
        let mut history = HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap();
        history.move_events_from(&state).unwrap();
        let id = history
            .insert_event(&event("done", EventClass::Ephemeral))
            .unwrap();
        assert_eq!(id, 8);
        let class: String = history
            .connection
            .query_row("SELECT class FROM events WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(class, "ephemeral");
    }
}

//! Reading job records back from `history.db` (ADR 0043, S2): the rows of jobs that have ended, as the record JSON they were written from. The
//! reader of the job store (`jobs::Store`) merges them with the record files.

use super::HistoryDb;
use crate::Result;
use crate::db::database_error;
use rusqlite::{OptionalExtension, params};

impl HistoryDb {
    /// The record of one job, as the text it was stored with; none when there is no such row.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message when the file cannot be read.
    pub fn job_record_text(&self, id: &str) -> Result<Option<String>> {
        database_error(
            self.connection
                .query_row("SELECT record FROM jobs WHERE id = ?1", [id], |row| {
                    row.get(0)
                })
                .optional(),
        )
    }

    /// The rows of at most `limit` jobs, newest first (`oldest_first`: the other way), with the state and parent filters (`state` empty: any
    /// state; `parent` none: any). Each is the id and the stored record text.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message when the file cannot be read.
    pub fn job_record_texts(
        &self,
        state: &str,
        parent: Option<&str>,
        limit: i64,
        oldest_first: bool,
    ) -> Result<Vec<(String, String)>> {
        let order = if oldest_first { "ASC" } else { "DESC" };
        let mut statement = database_error(self.connection.prepare(&format!(
            "SELECT id, record FROM jobs WHERE (?1 = '' OR state = ?1) AND (?2 IS NULL OR parent = ?2) ORDER BY id {order} LIMIT ?3"
        )))?;
        let rows = database_error(statement.query_map(params![state, parent, limit], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }))?;
        rows.map(database_error).collect()
    }
}

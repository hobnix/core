//! The move of the job records (`/var/lib/hs/jobs/<id>.json`) into `history.db` (hobnix/core#1340, ADR 0042 item 3c). It copies and never
//! renames or removes a file: the readers of the records (`sys jobs record`, the web interface) still read the files and the shell
//! writer (`hs_job`) still writes them. The files are renamed in the step that switches their readers. A job that is not finished stays
//! where it is; the next run takes it when it ended. The same record is never counted twice: its id is the key of the row.

use super::HistoryDb;
use crate::db::database_error;
use crate::jobs::{Record, format_iso, parse_iso, valid_id};
use crate::{Error, Result};
use rusqlite::{OptionalExtension, Transaction, params};
use std::path::Path;

/// What one run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct JobImport {
    /// Records that are rows now and were not before.
    pub imported: u64,
    /// Records that were rows already.
    pub known: u64,
    /// Records of jobs that have not ended; they are taken when they have.
    pub unfinished: u64,
    /// File names that are no readable record; they are left as they are.
    pub unreadable: Vec<String>,
}

fn is_finished(state: &str) -> bool {
    matches!(
        state,
        "ok" | "failed" | "cancelled" | "interrupted" | "skipped"
    )
}

fn is_failure(state: &str) -> bool {
    matches!(state, "failed" | "interrupted")
}

/// The UTC day (`YYYY-MM-DD`) of an epoch second.
fn day_of(seconds: i64) -> String {
    format_iso(seconds).chars().take(10).collect()
}

fn time_of(text: Option<&String>) -> Option<i64> {
    text.and_then(|text| parse_iso(text))
}

/// One row, and with it the day total of the job: in the same transaction, so that no total misses a job and none counts one twice.
/// Returns true when the row is new.
fn insert_job(
    transaction: &Transaction<'_>,
    record: &Record,
    text: &str,
    file: &str,
) -> Result<bool> {
    let state = record.state.clone().unwrap_or_default();
    let queued = time_of(record.queued.as_ref());
    let started = time_of(record.started.as_ref());
    let ended = time_of(record.ended.as_ref());
    let duration_ms = started
        .zip(ended)
        .map(|(start, end)| (end - start).max(0) * 1000);
    let operation = record.slug.clone().unwrap_or_else(|| "unknown".to_string());
    let error = record.error.as_ref();
    let known: bool = database_error(transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM jobs WHERE id = ?1)",
        [&record.id],
        |row| row.get(0),
    ))?;
    // a record that ended is written again when the file is (a result added after the end): the row follows it, the totals count it once
    database_error(transaction.execute(
        "INSERT INTO jobs (id, key, operation, person, source, parent, state, queued, started, ended, duration_ms, exit, error_code, \
         error_text, record, imported_from) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
         ON CONFLICT (id) DO UPDATE SET key = excluded.key, operation = excluded.operation, person = excluded.person, \
         source = excluded.source, parent = excluded.parent, state = excluded.state, queued = excluded.queued, started = excluded.started, \
         ended = excluded.ended, duration_ms = excluded.duration_ms, exit = excluded.exit, error_code = excluded.error_code, \
         error_text = excluded.error_text, record = excluded.record",
        params![
            record.id,
            record.key,
            operation,
            record.initiator,
            record.source,
            record.parent,
            state,
            queued,
            started,
            ended,
            duration_ms,
            record.exit,
            error.map(|error| error.category.as_str()),
            error.map(|error| error.message.as_str()),
            text,
            file
        ],
    ))?;
    if known {
        return Ok(false);
    }
    if let Some(day) = ended.or(started).or(queued).map(day_of) {
        database_error(transaction.execute(
            "INSERT INTO daily (day, operation, target, count, failures, duration_ms) VALUES (?1, ?2, '', 1, ?3, ?4) \
             ON CONFLICT (day, operation, target) DO UPDATE SET count = count + 1, failures = failures + excluded.failures, \
             duration_ms = duration_ms + excluded.duration_ms",
            params![day, operation, i64::from(is_failure(&state)), duration_ms.unwrap_or(0)],
        ))?;
    }
    Ok(true)
}

fn record_files(dir: &Path) -> Result<Vec<(String, std::path::PathBuf)>> {
    let entries = std::fs::read_dir(dir).map_err(|error| {
        let message = format!("cannot read {}: {error}", dir.display());
        if error.kind() == std::io::ErrorKind::NotFound {
            Error::missing(message)
        } else {
            Error::failed(message).because(error)
        }
    })?;
    let mut files: Vec<(String, std::path::PathBuf)> = entries
        .filter_map(std::result::Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name.strip_suffix(".json")?.to_string();
            valid_id(&id).then(|| (id, entry.path()))
        })
        .collect();
    files.sort();
    Ok(files)
}

impl HistoryDb {
    /// Copies the finished job records of `dir` that are not rows yet, with the day totals of the new ones, in one transaction. A record
    /// that cannot be read is named in the result and does not stop the others.
    ///
    /// # Errors
    /// `Missing` when the folder is not there. `Failed` with the `SQLite` message when a row cannot be written (nothing is kept then).
    pub fn import_job_records(&mut self, dir: &Path) -> Result<JobImport> {
        let files = record_files(dir)?;
        let mut report = JobImport::default();
        let transaction = database_error(self.connection.transaction())?;
        for (id, path) in files {
            let file = format!("{id}.json");
            let Ok(text) = std::fs::read_to_string(&path) else {
                report.unreadable.push(file);
                continue;
            };
            let Ok(mut record) = serde_json::from_str::<Record>(&text) else {
                report.unreadable.push(file);
                continue;
            };
            // the file name is the id: a record that says another one is not trusted
            record.id.get_or_insert_with(|| id.clone());
            if record.id.as_deref() != Some(id.as_str()) {
                report.unreadable.push(file);
                continue;
            }
            if !record.state.as_deref().is_some_and(is_finished) {
                report.unfinished += 1;
                continue;
            }
            if insert_job(&transaction, &record, text.trim_end(), &file)? {
                report.imported += 1;
            } else {
                report.known += 1;
            }
        }
        database_error(transaction.commit())?;
        Ok(report)
    }

    /// Writes the row of one record that has ended, with its day total when the row is new, in one transaction. A record that has not
    /// ended is not written (false). Used by the final write of a job (ADR 0043, S1); `text` is the record as it is in its file.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message when the row cannot be written.
    pub fn record_job(&mut self, record: &Record, text: &str) -> Result<bool> {
        let Some(id) = record.id.as_deref() else {
            return Ok(false);
        };
        if !record.state.as_deref().is_some_and(is_finished) {
            return Ok(false);
        }
        let transaction = database_error(self.connection.transaction())?;
        let new = insert_job(&transaction, record, text, &format!("{id}.json"))?;
        database_error(transaction.commit())?;
        Ok(new)
    }

    /// The number of job rows.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message when the file cannot be read.
    pub fn job_count(&self) -> Result<i64> {
        database_error(
            self.connection
                .query_row("SELECT COUNT(*) FROM jobs", [], |row| row.get(0)),
        )
    }

    /// The day total of an operation: count, failures and the summed duration in milliseconds; none when there is no row.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message when the file cannot be read.
    pub fn day_total(&self, day: &str, operation: &str) -> Result<Option<(i64, i64, i64)>> {
        database_error(
            self.connection
                .query_row(
                    "SELECT count, failures, duration_ms FROM daily WHERE day = ?1 AND operation = ?2 AND target = ''",
                    params![day, operation],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;

    fn write(dir: &TempDir, id: &str, state: &str, ended: &str, extra: &str) {
        let jobs = dir.0.join("jobs");
        std::fs::create_dir_all(&jobs).unwrap();
        let record = format!(
            "{{\"id\":\"{id}\",\"slug\":\"backup\",\"source\":\"cli\",\"initiator\":\"alice\",\"queued\":\"2026-11-30T10:00:00Z\",\"started\":\"2026-11-30T10:00:05Z\",\"ended\":\"{ended}\",\"state\":\"{state}\",\"exit\":0{extra}}}"
        );
        std::fs::write(jobs.join(format!("{id}.json")), record).unwrap();
    }

    fn history(dir: &TempDir) -> HistoryDb {
        HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap()
    }

    const FIRST_JOB: &str = "20261130-100000-backup-abcd";
    const SECOND_JOB: &str = "20261130-110000-backup-efgh";
    const THIRD_JOB: &str = "20261201-090000-backup-ijkl";

    #[test]
    fn finished_records_become_rows_with_typed_fields_and_totals() {
        let dir = TempDir::new("jobs-import");
        write(&dir, FIRST_JOB, "ok", "2026-11-30T10:01:05Z", "");
        write(
            &dir,
            SECOND_JOB,
            "failed",
            "2026-11-30T10:00:35Z",
            ",\"error\":{\"category\":\"exit\",\"message\":\"boom\"}",
        );
        let mut history = history(&dir);
        let report = history.import_job_records(&dir.0.join("jobs")).unwrap();
        assert_eq!(
            (report.imported, report.known, report.unfinished),
            (2, 0, 0)
        );
        assert_eq!(history.job_count().unwrap(), 2);
        // 60 s and 30 s; one of the two failed
        assert_eq!(
            history.day_total("2026-11-30", "backup").unwrap(),
            Some((2, 1, 90_000))
        );
        let (person, code, text): (String, String, String) = history
            .connection
            .query_row(
                "SELECT person, error_code, error_text FROM jobs WHERE id = ?1",
                [SECOND_JOB],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (person.as_str(), code.as_str(), text.as_str()),
            ("alice", "exit", "boom")
        );
    }

    #[test]
    fn a_second_run_adds_neither_rows_nor_totals() {
        let dir = TempDir::new("jobs-twice");
        write(&dir, FIRST_JOB, "ok", "2026-11-30T10:01:05Z", "");
        let mut history = history(&dir);
        history.import_job_records(&dir.0.join("jobs")).unwrap();
        let report = history.import_job_records(&dir.0.join("jobs")).unwrap();
        assert_eq!((report.imported, report.known), (0, 1));
        assert_eq!(
            history.day_total("2026-11-30", "backup").unwrap(),
            Some((1, 0, 60_000))
        );
    }

    #[test]
    fn a_job_that_has_not_ended_waits_and_is_taken_later() {
        let dir = TempDir::new("jobs-unfinished");
        write(&dir, THIRD_JOB, "running", "null", "");
        let mut history = history(&dir);
        let report = history.import_job_records(&dir.0.join("jobs")).unwrap();
        assert_eq!((report.imported, report.unfinished), (0, 1));
        assert_eq!(history.job_count().unwrap(), 0);
        write(&dir, THIRD_JOB, "ok", "2026-12-01T09:01:00Z", "");
        assert_eq!(
            history
                .import_job_records(&dir.0.join("jobs"))
                .unwrap()
                .imported,
            1
        );
        assert_eq!(
            history
                .day_total("2026-12-01", "backup")
                .unwrap()
                .map(|record| record.0),
            Some(1)
        );
    }

    #[test]
    fn what_is_no_record_is_named_and_the_files_stay() {
        let dir = TempDir::new("jobs-bad");
        write(&dir, FIRST_JOB, "ok", "2026-11-30T10:01:05Z", "");
        let jobs = dir.0.join("jobs");
        std::fs::write(jobs.join("20261130-120000-x-aaaa.json"), "not json").unwrap();
        std::fs::write(
            jobs.join("20261130-130000-x-bbbb.json"),
            "{\"id\":\"another\",\"state\":\"ok\"}",
        )
        .unwrap();
        std::fs::write(jobs.join("notes.txt"), "x").unwrap();
        let mut history = history(&dir);
        let report = history.import_job_records(&jobs).unwrap();
        assert_eq!(report.imported, 1);
        assert_eq!(
            report.unreadable,
            ["20261130-120000-x-aaaa.json", "20261130-130000-x-bbbb.json"]
        );
        assert!(jobs.join(format!("{FIRST_JOB}.json")).is_file());
        assert!(jobs.join("notes.txt").is_file());
    }

    #[test]
    fn a_missing_folder_is_missing() {
        let dir = TempDir::new("jobs-nodir");
        let mut history = history(&dir);
        let result = history.import_job_records(&dir.0.join("jobs"));
        assert!(matches!(result, Err(Error::Missing(_))));
    }

    fn side(dir: &TempDir) -> rusqlite::Connection {
        rusqlite::Connection::open(dir.0.join("history.db")).unwrap()
    }

    fn count(connection: &rusqlite::Connection, sql: &str) -> i64 {
        connection.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    /// A store of job records in the folder of the test, mirrored to `history.db` when `mirrored` (setting history and the file made).
    fn store_in(dir: &TempDir, mirrored: bool) -> crate::jobs::Store {
        let settings = dir.0.join("settings");
        std::fs::create_dir_all(&settings).unwrap();
        if mirrored {
            std::fs::write(settings.join("historyStore"), "history\n").unwrap();
            drop(history(dir));
        }
        let config = crate::system::Config::from_variables([
            ("HS_STATE_DIR", dir.0.as_os_str().to_owned()),
            ("HS_JOBS_DIR", dir.0.join("jobs").into_os_string()),
        ]);
        crate::jobs::Store::new(dir.0.join("jobs")).mirrored_to_history(&config)
    }

    fn new_job(store: &crate::jobs::Store) -> String {
        store
            .new_record(&crate::jobs::NewJob {
                slug: "pool-sync",
                description: "hs pool sync",
                unit: "hs-job-pool-sync",
                source: "cli",
                initiator: "alice",
                ..crate::jobs::NewJob::default()
            })
            .unwrap()
    }

    #[test]
    fn the_final_write_of_a_job_also_writes_its_row_and_total_and_a_second_write_changes_no_total()
    {
        let dir = TempDir::new("jobs-sink");
        let store = store_in(&dir, true);
        let id = new_job(&store);
        store.run(&id).unwrap();
        let db = side(&dir);
        assert_eq!(
            count(&db, "SELECT COUNT(*) FROM jobs"),
            0,
            "a running job is not a row"
        );
        store.finish(&id, 1).unwrap();
        assert_eq!(
            count(&db, "SELECT COUNT(*) FROM jobs WHERE state = 'failed'"),
            1
        );
        assert_eq!(
            count(&db, "SELECT count FROM daily WHERE operation = 'pool-sync'"),
            1
        );
        assert_eq!(
            count(
                &db,
                "SELECT failures FROM daily WHERE operation = 'pool-sync'"
            ),
            1
        );
        // the ended record is written again (a key set after the end): the row follows, the total stays
        store.set_key(&id, "pools sync").unwrap();
        assert_eq!(
            count(&db, "SELECT COUNT(*) FROM jobs WHERE key = 'pools sync'"),
            1
        );
        assert_eq!(
            count(&db, "SELECT count FROM daily WHERE operation = 'pool-sync'"),
            1
        );
        // ADR 0043, S3: the row is there, so the file is renamed, also after the second write
        let jobs = dir.0.join("jobs");
        assert!(!jobs.join(format!("{id}.json")).exists());
        assert!(jobs.join(format!("{id}.json.moved")).is_file());
    }

    #[test]
    fn without_the_setting_or_without_the_file_nothing_is_written_to_history_db() {
        let dir = TempDir::new("jobs-nosink");
        let store = store_in(&dir, false);
        let id = new_job(&store);
        store.finish(&id, 0).unwrap();
        assert!(!dir.0.join("history.db").exists());
    }

    #[test]
    fn a_row_that_cannot_be_written_does_not_fail_the_job_and_the_file_is_there() {
        let dir = TempDir::new("jobs-broken-sink");
        let store = store_in(&dir, true);
        // the database goes away after the store was made
        std::fs::remove_file(dir.0.join("history.db")).unwrap();
        let id = new_job(&store);
        assert!(store.finish(&id, 0).is_ok());
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("ok"));
    }
}

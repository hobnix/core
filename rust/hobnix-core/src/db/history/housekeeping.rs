//! The daily housekeeping of `history.db` (hobnix/core#1340, plan 6.2, ADR 0042 Decided 5): the age limits by class, then the storage limit.
//! It never removes the daily totals, a job that has not ended, a failed, interrupted or destructive job's details, or an `important` event:
//! when only those are left over the limit it warns and a person decides what to delete. The numbers are starting values.

use super::HistoryDb;
use crate::db::database_error;
use crate::{Error, Result};
use rusqlite::params;
use std::path::Path;

const SECONDS_PER_DAY: i64 = 86_400;
/// Rows removed or cleared in one statement while the storage limit is enforced: the size is looked at again after each.
const CHUNK: i64 = 200;
/// A warning comes before the limit is reached (plan 6.2: "an early warning").
const WARN_PERCENT: u64 = 80;
/// Space is given back with a `VACUUM` only when this much of the file is free pages (a `VACUUM` locks the file and needs room for a copy).
const VACUUM_FREE_PERCENT: u64 = 25;
const VACUUM_FREE_MIN_BYTES: u64 = 64 * 1024 * 1024;

/// What is kept: two settings and the fixed classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How long detailed history is kept: `normal` events and the details of jobs that went well (default 365 days).
    pub detail_days: i64,
    /// The storage limit in bytes of used pages (default 2 GiB).
    pub max_bytes: u64,
    /// `ephemeral` events (7 days).
    pub ephemeral_days: i64,
    /// `metric` events (35 days).
    pub metric_days: i64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            detail_days: 365,
            max_bytes: 2 * 1024 * 1024 * 1024,
            ephemeral_days: 7,
            metric_days: 35,
        }
    }
}

const BYTES_PER_GB: u64 = 1024 * 1024 * 1024;

/// A whole number above zero from the setting file `name` in `dir`; `default` when there is no file or it is empty.
fn setting_number(dir: &Path, name: &str, default: u64) -> Result<u64> {
    let text = match std::fs::read_to_string(dir.join(name)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(default),
        Err(error) => {
            return Err(Error::failed(format!("setting {name}: {error}")).because(error));
        }
    };
    let word = text.lines().next().map_or("", str::trim);
    if word.is_empty() {
        return Ok(default);
    }
    match word.parse::<u64>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(Error::refused(format!(
            "setting {name} is \"{word}\": it must be a whole number above zero"
        ))),
    }
}

impl Limits {
    /// The limits the settings name: `historyDetailDays` (default 365) and `historyMaxGB` (default 2; a GB here is 1024 x 1024 x 1024
    /// bytes), as files in the settings folder.
    ///
    /// # Errors
    /// `Refused` for a value that is not a whole number above zero: the limits are not guessed.
    pub fn from_settings(settings_dir: &Path) -> Result<Self> {
        let standard = Self::default();
        let days = setting_number(
            settings_dir,
            "historyDetailDays",
            u64::try_from(standard.detail_days).unwrap_or(365),
        )?;
        let gigabytes = setting_number(
            settings_dir,
            "historyMaxGB",
            standard.max_bytes / BYTES_PER_GB,
        )?;
        Ok(Self {
            detail_days: i64::try_from(days).unwrap_or(i64::MAX),
            max_bytes: gigabytes.saturating_mul(BYTES_PER_GB),
            ..standard
        })
    }
}

/// What a run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cleanup {
    /// Events removed because of their age, by class.
    pub ephemeral: u64,
    /// See above.
    pub metric: u64,
    /// See above.
    pub normal: u64,
    /// Job rows whose details and saved output were cleared because of their age.
    pub job_details: u64,
    /// Rows or details removed only because the storage limit was reached.
    pub for_space: u64,
    /// Used bytes at the end.
    pub used_bytes: u64,
    /// Lines for the journal and the health check.
    pub warnings: Vec<String>,
}

fn cutoff(now: i64, days: i64) -> i64 {
    now.saturating_sub(days.saturating_mul(SECONDS_PER_DAY))
}

fn changed(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

impl HistoryDb {
    fn pragma_number(&self, name: &str) -> Result<u64> {
        let value: i64 = database_error(self.connection.query_row(
            &format!("PRAGMA {name}"),
            [],
            |row| row.get(0),
        ))?;
        Ok(u64::try_from(value).unwrap_or(0))
    }

    /// Pages in use times the page size: what the limit counts. Free pages are not used.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message when the file cannot be read.
    pub fn used_bytes(&self) -> Result<u64> {
        let used_pages = self
            .pragma_number("page_count")?
            .saturating_sub(self.pragma_number("freelist_count")?);
        Ok(used_pages.saturating_mul(self.pragma_number("page_size")?))
    }

    /// The size of the file and how much of it is free pages.
    fn file_bytes(&self) -> Result<(u64, u64)> {
        let size = self.pragma_number("page_size")?;
        Ok((
            self.pragma_number("page_count")?.saturating_mul(size),
            self.pragma_number("freelist_count")?.saturating_mul(size),
        ))
    }

    fn delete_events(&self, class: &str, before: i64) -> Result<u64> {
        database_error(self.connection.execute(
            "DELETE FROM events WHERE class = ?1 AND time < ?2",
            params![class, before],
        ))
        .map(changed)
    }

    /// The details and saved output of jobs that went well and are older than `before`; the summary row stays.
    fn clear_job_details(&self, before: i64, limit: i64) -> Result<u64> {
        database_error(self.connection.execute(
            "UPDATE jobs SET details = NULL, output = NULL WHERE id IN (SELECT id FROM jobs WHERE ended IS NOT NULL AND ended < ?1 \
             AND state IN ('ok', 'cancelled', 'skipped') AND destructive = 0 AND (details IS NOT NULL OR output IS NOT NULL) \
             ORDER BY ended LIMIT ?2)",
            params![before, limit],
        ))
        .map(changed)
    }

    fn delete_oldest_normal(&self, limit: i64) -> Result<u64> {
        database_error(self.connection.execute(
            "DELETE FROM events WHERE id IN (SELECT id FROM events WHERE class = 'normal' ORDER BY time, id LIMIT ?1)",
            [limit],
        ))
        .map(changed)
    }

    /// The age limits, then the storage limit, then (when a lot of the file is free) a `VACUUM`.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message when the file cannot be read or written; what was removed before stays removed.
    pub fn housekeeping(&mut self, now: i64, limits: &Limits) -> Result<Cleanup> {
        if limits.detail_days < 1 || limits.max_bytes == 0 {
            return Err(Error::refused(
                "history.db: the days and the storage limit must be above zero",
            ));
        }
        let mut done = Cleanup {
            ephemeral: self.delete_events("ephemeral", cutoff(now, limits.ephemeral_days))?,
            metric: self.delete_events("metric", cutoff(now, limits.metric_days))?,
            normal: self.delete_events("normal", cutoff(now, limits.detail_days))?,
            ..Cleanup::default()
        };
        let old = cutoff(now, limits.detail_days);
        loop {
            let cleared = self.clear_job_details(old, 1_000)?;
            done.job_details += cleared;
            if cleared < 1_000 {
                break;
            }
        }
        self.enforce_limit(limits, &mut done)?;
        self.give_space_back()?;
        done.used_bytes = self.used_bytes()?;
        if done.used_bytes > limits.max_bytes {
            done.warnings.push(
                "history.db is over its limit and only data that is never removed is left: delete or move history by hand".to_string(),
            );
        } else if done.used_bytes.saturating_mul(100)
            >= limits.max_bytes.saturating_mul(WARN_PERCENT)
        {
            done.warnings.push(format!(
                "history.db uses {} of {} bytes ({WARN_PERCENT} percent is the early warning)",
                done.used_bytes, limits.max_bytes
            ));
        }
        Ok(done)
    }

    /// Short-lived and raw data first, then older job details, then older normal events, until the file is under its limit.
    fn enforce_limit(&self, limits: &Limits, done: &mut Cleanup) -> Result<()> {
        if self.used_bytes()? <= limits.max_bytes {
            return Ok(());
        }
        for class in ["ephemeral", "metric"] {
            done.for_space += database_error(
                self.connection
                    .execute("DELETE FROM events WHERE class = ?1", [class]),
            )
            .map(changed)?;
        }
        while self.used_bytes()? > limits.max_bytes {
            let cleared = self.clear_job_details(i64::MAX, CHUNK)?;
            done.for_space += cleared;
            if cleared == 0 {
                break;
            }
        }
        while self.used_bytes()? > limits.max_bytes {
            let removed = self.delete_oldest_normal(CHUNK)?;
            done.for_space += removed;
            if removed == 0 {
                break;
            }
        }
        Ok(())
    }

    fn give_space_back(&self) -> Result<()> {
        let (total, free) = self.file_bytes()?;
        if free >= VACUUM_FREE_MIN_BYTES
            && free.saturating_mul(100) >= total.saturating_mul(VACUUM_FREE_PERCENT)
        {
            database_error(self.connection.execute_batch("VACUUM"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;
    use rusqlite::Connection;

    const NOW: i64 = 1_800_000_000;
    const DAY: i64 = SECONDS_PER_DAY;

    fn open(dir: &TempDir) -> HistoryDb {
        HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap()
    }

    fn side(dir: &TempDir) -> Connection {
        Connection::open(dir.0.join("history.db")).unwrap()
    }

    fn event(
        connection: &Connection,
        age_days: i64,
        class: &str,
        kind: &str,
        payload_bytes: usize,
    ) {
        connection
            .execute(
                "INSERT INTO events (time, kind, class, payload) VALUES (?1, ?2, ?3, ?4)",
                params![NOW - age_days * DAY, kind, class, "x".repeat(payload_bytes)],
            )
            .unwrap();
    }

    fn job(
        connection: &Connection,
        id: &str,
        age_days: i64,
        state: &str,
        destructive: i64,
        details: &str,
    ) {
        connection.execute(
            "INSERT INTO jobs (id, operation, state, ended, destructive, details, output, record) VALUES (?1, 'backup', ?2, ?3, ?4, ?5, ?5, '{}')",
            params![id, state, NOW - age_days * DAY, destructive, details],
        )
        .unwrap();
    }

    fn count(connection: &Connection, sql: &str) -> i64 {
        connection.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn the_age_limits_follow_the_classes() {
        let dir = TempDir::new("keep-ages");
        let mut history = open(&dir);
        let connection = side(&dir);
        event(&connection, 8, "ephemeral", "a", 10);
        event(&connection, 6, "ephemeral", "b", 10);
        event(&connection, 40, "metric", "c", 10);
        event(&connection, 30, "metric", "d", 10);
        event(&connection, 400, "normal", "e", 10);
        event(&connection, 300, "normal", "f", 10);
        event(&connection, 4000, "important", "g", 10);
        let done = history.housekeeping(NOW, &Limits::default()).unwrap();
        assert_eq!((done.ephemeral, done.metric, done.normal), (1, 1, 1));
        let kinds: Vec<String> = connection
            .prepare("SELECT kind FROM events ORDER BY kind")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|row| row.unwrap())
            .collect();
        assert_eq!(kinds, ["b", "d", "f", "g"]);
    }

    #[test]
    fn old_details_of_good_jobs_go_and_the_summary_the_failures_and_the_destructive_stay() {
        let dir = TempDir::new("keep-jobs");
        let mut history = open(&dir);
        let connection = side(&dir);
        job(&connection, "ok-old", 400, "ok", 0, "plan and output");
        job(&connection, "ok-new", 10, "ok", 0, "plan and output");
        job(
            &connection,
            "failed-old",
            400,
            "failed",
            0,
            "plan and output",
        );
        job(
            &connection,
            "interrupted-old",
            400,
            "interrupted",
            0,
            "plan and output",
        );
        job(
            &connection,
            "destructive-old",
            400,
            "ok",
            1,
            "plan and output",
        );
        connection.execute("INSERT INTO jobs (id, operation, state, record, details) VALUES ('running', 'backup', 'running', '{}', 'live')", [])
            .unwrap();
        let done = history.housekeeping(NOW, &Limits::default()).unwrap();
        assert_eq!(done.job_details, 1);
        assert_eq!(count(&connection, "SELECT COUNT(*) FROM jobs"), 6);
        let kept = |id: &str| -> Option<String> {
            connection
                .query_row("SELECT details FROM jobs WHERE id = ?1", [id], |row| {
                    row.get(0)
                })
                .unwrap()
        };
        assert_eq!(kept("ok-old"), None);
        for id in [
            "ok-new",
            "failed-old",
            "interrupted-old",
            "destructive-old",
            "running",
        ] {
            assert!(kept(id).is_some(), "{id}");
        }
        assert_eq!(
            count(
                &connection,
                "SELECT COUNT(*) FROM jobs WHERE id = 'ok-old' AND output IS NULL"
            ),
            1
        );
    }

    #[test]
    fn the_daily_totals_are_never_touched() {
        let dir = TempDir::new("keep-daily");
        let mut history = open(&dir);
        let connection = side(&dir);
        connection.execute("INSERT INTO daily (day, operation, count, failures, duration_ms) VALUES ('2020-01-01', 'backup', 5, 1, 900)", [])
            .unwrap();
        let tight = Limits {
            max_bytes: 1,
            ..Limits::default()
        };
        history.housekeeping(NOW, &tight).unwrap();
        assert_eq!(count(&connection, "SELECT count FROM daily"), 5);
    }

    #[test]
    fn the_storage_limit_removes_short_lived_first_then_old_normal_and_keeps_the_newest_and_the_important()
     {
        let dir = TempDir::new("keep-space");
        let mut history = open(&dir);
        let connection = side(&dir);
        for age in 0..300 {
            event(
                &connection,
                age % 100,
                "normal",
                &format!("n{age:03}"),
                4_000,
            );
        }
        for age in 0..50 {
            event(&connection, age % 5, "ephemeral", "flash", 4_000);
        }
        event(&connection, 3, "important", "alarm", 4_000);
        let before = history.used_bytes().unwrap();
        let limits = Limits {
            max_bytes: before / 2,
            ..Limits::default()
        };
        let done = history.housekeeping(NOW, &limits).unwrap();
        assert!(
            done.used_bytes <= limits.max_bytes,
            "{} > {}",
            done.used_bytes,
            limits.max_bytes
        );
        assert!(done.for_space > 0);
        assert_eq!(
            count(
                &connection,
                "SELECT COUNT(*) FROM events WHERE class = 'ephemeral'"
            ),
            0
        );
        assert_eq!(
            count(
                &connection,
                "SELECT COUNT(*) FROM events WHERE kind = 'alarm'"
            ),
            1
        );
        // the oldest normal rows went, the newest stay
        let oldest = count(
            &connection,
            "SELECT MIN(time) FROM events WHERE class = 'normal'",
        );
        assert!(oldest > NOW - 100 * DAY, "{oldest}");
        assert!(
            done.warnings
                .iter()
                .all(|w| !w.contains("only data that is never removed"))
        );
    }

    #[test]
    fn when_only_protected_data_is_left_over_the_limit_it_warns_and_removes_nothing_more() {
        let dir = TempDir::new("keep-protected");
        let mut history = open(&dir);
        let connection = side(&dir);
        for n in 0..40 {
            event(&connection, 5, "important", &format!("i{n}"), 4_000);
        }
        job(&connection, "failed", 5, "failed", 0, &"d".repeat(20_000));
        let limits = Limits {
            max_bytes: 1,
            ..Limits::default()
        };
        let done = history.housekeeping(NOW, &limits).unwrap();
        assert_eq!(count(&connection, "SELECT COUNT(*) FROM events"), 40);
        assert_eq!(
            count(
                &connection,
                "SELECT COUNT(*) FROM jobs WHERE details IS NOT NULL"
            ),
            1
        );
        assert!(
            done.warnings
                .iter()
                .any(|w| w.contains("only data that is never removed")),
            "{:?}",
            done.warnings
        );
    }

    #[test]
    fn an_early_warning_comes_before_the_limit_and_a_second_run_changes_nothing() {
        let dir = TempDir::new("keep-warn");
        let mut history = open(&dir);
        let connection = side(&dir);
        event(&connection, 1, "important", "x", 40_000);
        let used = history.used_bytes().unwrap();
        let limits = Limits {
            max_bytes: used + used / 10,
            ..Limits::default()
        };
        let done = history.housekeeping(NOW, &limits).unwrap();
        assert!(
            done.warnings.iter().any(|w| w.contains("early warning")),
            "{:?}",
            done.warnings
        );
        let again = history.housekeeping(NOW, &limits).unwrap();
        assert_eq!(
            (again.ephemeral, again.metric, again.normal, again.for_space),
            (0, 0, 0, 0)
        );
        assert_eq!(count(&connection, "SELECT COUNT(*) FROM events"), 1);
    }

    #[test]
    fn the_limits_come_from_the_settings_with_the_defaults_when_there_are_none() {
        let dir = TempDir::new("keep-settings");
        assert_eq!(Limits::from_settings(&dir.0).unwrap(), Limits::default());
        std::fs::write(dir.0.join("historyDetailDays"), "30\n").unwrap();
        std::fs::write(dir.0.join("historyMaxGB"), "5\n").unwrap();
        let set = Limits::from_settings(&dir.0).unwrap();
        assert_eq!(
            (set.detail_days, set.max_bytes),
            (30, 5 * 1024 * 1024 * 1024)
        );
        assert_eq!((set.ephemeral_days, set.metric_days), (7, 35));
    }

    #[test]
    fn a_setting_that_is_no_number_above_zero_is_refused_and_not_guessed() {
        for bad in ["0", "-3", "many", "1.5", "2GB"] {
            let dir = TempDir::new("keep-bad-setting");
            std::fs::write(dir.0.join("historyMaxGB"), bad).unwrap();
            assert!(
                matches!(Limits::from_settings(&dir.0), Err(Error::Refused(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_limit_of_zero_is_refused() {
        let dir = TempDir::new("keep-zero");
        let mut history = open(&dir);
        let none = Limits {
            max_bytes: 0,
            ..Limits::default()
        };
        assert!(matches!(
            history.housekeeping(NOW, &none),
            Err(Error::Refused(_))
        ));
        let days = Limits {
            detail_days: 0,
            ..Limits::default()
        };
        assert!(matches!(
            history.housekeeping(NOW, &days),
            Err(Error::Refused(_))
        ));
    }
}

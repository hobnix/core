//! The record files: where they are, how one is read, and how it is changed atomically under its lock.

use super::failure::{failed, strerror};
use super::job_id::valid_id;
use super::record::Record;
use crate::db::history::HistoryDb;
use crate::db::history_store::{EventStore, HistoryPaths, event_store};
use crate::log;
use crate::system::Config;
use crate::{Error, Result};
use std::fs::{self, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How often [`Store::locked_within`] tries a taken lock again.
const LOCK_RETRY: Duration = Duration::from_millis(50);

/// A lock file that cannot be opened or locked.
fn cannot_lock(error: std::io::Error) -> Error {
    failed(format!("cannot lock record: {}", strerror(&error))).because(error)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

/// The id a file of this name is the record of. Exactly as job-record.py: `.JSON` is not a record.
pub(super) fn record_id(file_name: &str) -> Option<&str> {
    file_name.strip_suffix(".json")
}

/// Fill the temporary file of a record: all of its bytes, fsync, mode 0644.
fn write_whole(mut file: fs::File, temporary: &Path, record: &Record) -> std::io::Result<()> {
    let mut text = serde_json::to_string_pretty(record).map_err(std::io::Error::other)?;
    text.push('\n');
    file.write_all(text.as_bytes())?;
    file.flush()?;
    file.sync_all()?;
    drop(file);
    set_mode(temporary, 0o644)
}

/// Atomic write: temp file in the same directory, fsync, mode 0644, rename.
fn replace_file(path: &Path, temporary: &Path, record: &Record) -> std::io::Result<()> {
    write_whole(fs::File::create(temporary)?, temporary, record)?;
    fs::rename(temporary, path)
}

/// Atomic write that never replaces: as `replace_file`, but a hard link gives the file its name, which fails when the name exists.
/// The temporary file must not exist yet, and it is removed afterwards.
fn create_file(path: &Path, temporary: &Path, record: &Record) -> std::io::Result<()> {
    // a failure here means the temporary file is not ours: nothing to remove
    let file = fs::File::create_new(temporary)?;
    let linked = write_whole(file, temporary, record).and_then(|()| fs::hard_link(temporary, path));
    remove_leftover(temporary);
    linked
}

/// `<path>.<ending>`: where a record is written before it gets its name.
fn temporary_path(path: &Path, ending: &str) -> PathBuf {
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(".");
    temporary.push(ending);
    PathBuf::from(temporary)
}

fn cannot_write(error: std::io::Error) -> Error {
    failed(format!("cannot write record: {}", strerror(&error))).because(error)
}

/// How [`Store::save_new`] ended when nothing went wrong.
#[derive(Debug)]
pub(super) enum Claim {
    /// The record is there, under the id it carries.
    Made,
    /// The id is in use; nothing was written. The error is what the system said.
    Taken(std::io::Error),
}

/// Removes a file the job store no longer needs.
pub(super) fn remove_leftover(path: &Path) {
    if fs::remove_file(path).is_err() {
        // Nothing to do, and no caller that could: its own work is done or has failed for another reason. Most often the file was
        // never there. One that stays is clutter; while its record exists, `retention` tries it again when it removes the record.
    }
}

/// The directory of records and its rate limit.
#[derive(Debug)]
pub struct Store {
    /// Where the record files are.
    pub dir: PathBuf,
    /// Seconds between two step (or progress) writes of one job (`HS_JOB_RATE`, default 1).
    pub rate: f64,
    /// `history.db`, when the setting `historyStore` says history and the file is there: a job that has ended is also written there (ADR 0043,
    /// S1). The file stays the truth; a row that cannot be written is a line on stderr and changes nothing else.
    history: Option<PathBuf>,
}

impl Store {
    /// A store of the records in `dir`, with a rate limit of one second. Nothing is read or made yet.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Store {
            dir: dir.into(),
            rate: 1.0,
            history: None,
        }
    }

    /// The same store, with the ended jobs also written to `history.db` when the setting `historyStore` says history and the file exists.
    #[must_use]
    pub fn mirrored_to_history(mut self, config: &Config) -> Self {
        let paths = HistoryPaths::from_config(config);
        let history = matches!(event_store(&paths.settings_dir), Ok(EventStore::History));
        self.history = (history && paths.history_db.is_file()).then_some(paths.history_db);
        self
    }

    /// `history.db` when this store mirrors to it (the setting says history and the file is there).
    pub(super) fn history_path(&self) -> Option<&PathBuf> {
        self.history.as_ref()
    }

    /// The row of an ended record in `history.db`, as best effort: the record file is written already.
    fn mirror(&self, record: &Record) {
        let Some(path) = &self.history else {
            return;
        };
        if !record
            .state
            .as_deref()
            .is_some_and(|state| !matches!(state, "queued" | "running" | "waiting"))
        {
            return;
        }
        let Ok(text) = serde_json::to_string_pretty(record) else {
            return;
        };
        let written =
            HistoryDb::open_existing(path).and_then(|mut db| db.record_job(record, &text));
        if written.is_ok() {
            self.retire_file(record.id.as_deref().unwrap_or(""));
        }
        if let Err(error) = written {
            let id = record.id.as_deref().unwrap_or("");
            let line = log::format(
                log::Level::Warn,
                "history_job_not_written",
                &[("job", id), ("error", &error.to_string())],
            );
            // best effort: a lost line changes nothing
            writeln!(std::io::stderr(), "{line}").unwrap_or_default();
        }
    }

    pub(super) fn path_of(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err(failed("bad job id"));
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    pub(super) fn lock_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.lock"))
    }

    pub(super) fn ensure_dir(&self) -> Result<()> {
        let directory = &self.dir;
        fs::create_dir_all(directory)
            .and_then(|()| set_mode(directory, 0o755))
            .map_err(|error| {
                failed(format!(
                    "cannot create {}: {}",
                    directory.display(),
                    strerror(&error)
                ))
                .because(error)
            })
    }

    /// The names of the record files; None when the directory cannot be read.
    pub(super) fn record_file_names(&self) -> Option<Vec<String>> {
        let entries = fs::read_dir(&self.dir).ok()?;
        Some(
            entries
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .filter(|name| record_id(name).is_some())
                .collect(),
        )
    }

    /// The ids of the core jobs (those with a details file), sorted; none while the directory does not exist. Fails closed: a
    /// directory or an entry that cannot be read is an error, because the job not seen might be one that must not be cut off.
    ///
    /// # Errors
    /// `Failed` when the directory or one of its entries cannot be read.
    pub fn core_job_ids(&self) -> Result<Vec<String>> {
        let cannot_list = |error: std::io::Error| {
            failed(format!(
                "cannot read the job directory: {}",
                strerror(&error)
            ))
            .because(error)
        };
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(cannot_list(error)),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let name = entry.map_err(cannot_list)?.file_name();
            // a name that is not UTF-8 is no details file of a job id
            if let Some(id) = name.to_str().and_then(|text| text.strip_suffix(".details"))
                && valid_id(id)
            {
                ids.push(id.to_string());
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// Read one record. No lock is taken: a writer replaces the file in one step.
    ///
    /// # Errors
    /// `Failed` for a bad job id, a record that cannot be read (also: no such record), and a file that is not JSON, not an object, or
    /// has a field of the wrong type.
    pub fn load(&self, id: &str) -> Result<Record> {
        let path = self.path_of(id)?;
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            // a job whose file was renamed away (ADR 0043, S3) is read from its row
            Err(error) if error.kind() == ErrorKind::NotFound => self
                .row_text_of_missing_file(id)
                .map(String::into_bytes)
                .ok_or_else(|| {
                    failed(format!("cannot read record {id}: {}", strerror(&error))).because(error)
                })?,
            Err(error) => {
                return Err(
                    failed(format!("cannot read record {id}: {}", strerror(&error))).because(error),
                );
            }
        };
        let not_json = || failed(format!("record {id} is not valid JSON"));
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| not_json().because(error))?;
        if !value.is_object() {
            return Err(failed(format!("record {id} is not an object")));
        }
        // mirrored difference: a field of the wrong type is "not valid JSON" here; Python carries it along
        serde_json::from_value(value).map_err(|error| not_json().because(error))
    }

    /// Write one record, see `replace_file`.
    pub(super) fn save(&self, record: &Record) -> Result<()> {
        // mirrored: the file name comes from the id inside the record, not from the id asked for
        let path = self.path_of(record.id.as_deref().unwrap_or(""))?;
        let temporary = temporary_path(&path, &format!("{}.tmp", std::process::id()));
        replace_file(&path, &temporary, record).map_err(|error| {
            remove_leftover(&temporary);
            cannot_write(error)
        })?;
        self.mirror(record);
        Ok(())
    }

    /// Write a record that must not exist yet, see `create_file`: also between processes, no record is ever replaced.
    pub(super) fn save_new(&self, record: &Record) -> Result<Claim> {
        // two threads of one process must not want the same temporary file
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let path = self.path_of(record.id.as_deref().unwrap_or(""))?;
        // never the name `save` uses: after a crash this file can be a second name of the record, and `save` would truncate it
        let ending = format!(
            "{}.{}.new.tmp",
            std::process::id(),
            NUMBER.fetch_add(1, Ordering::Relaxed)
        );
        match create_file(&path, &temporary_path(&path, &ending), record) {
            Ok(()) => Ok(Claim::Made),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(Claim::Taken(error)),
            Err(error) => Err(cannot_write(error)),
        }
    }

    /// Run `work` under an exclusive lock `<id>.lock`.
    /// mirrored: the lock file is made from the id as given, before it is checked.
    pub(super) fn locked<T>(&self, id: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let file = self.lock_file(id)?;
        file.lock().map_err(cannot_lock)?;
        work()
    }

    /// As [`Store::locked`], but waits at most `wait` for the lock: None, and `work` not run, when it is still taken then. For the
    /// job monitor, whose look must end in time; the writers of the job itself wait as long as it takes.
    pub(super) fn locked_within<T>(
        &self,
        id: &str,
        wait: Duration,
        work: impl FnOnce() -> Result<T>,
    ) -> Result<Option<T>> {
        let file = self.lock_file(id)?;
        let deadline = Instant::now() + wait;
        loop {
            match file.try_lock() {
                Ok(()) => return work().map(Some),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(LOCK_RETRY.min(deadline - Instant::now()));
                }
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => return Err(cannot_lock(error)),
            }
        }
    }

    /// The open lock file `<id>.lock`, not locked yet.
    fn lock_file(&self, id: &str) -> Result<fs::File> {
        let mut options = fs::OpenOptions::new();
        options.create(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o644);
        }
        options.open(self.lock_path(id)).map_err(cannot_lock)
    }

    /// Read-modify-write of one record under its lock; nothing is written when `change` refuses.
    pub(super) fn update(
        &self,
        id: &str,
        change: impl FnOnce(&mut Record) -> Result<()>,
    ) -> Result<()> {
        self.locked(id, || {
            let mut record = self.load(id)?;
            change(&mut record)?;
            self.save(&record)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::test_support::TemporaryDirectory;

    #[test]
    fn errors_are_one_line_messages() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        assert_eq!(store.load("nope").unwrap_err().to_string(), "bad job id");
        let id = "20240101-120000-gone-abcd";
        assert!(
            store
                .run(id)
                .unwrap_err()
                .to_string()
                .starts_with("cannot lock record: ")
        );
        fs::create_dir_all(&store.dir).unwrap();
        #[cfg(unix)]
        assert_eq!(
            store.load(id).unwrap_err().to_string(),
            format!("cannot read record {id}: No such file or directory")
        );
        fs::write(store.dir.join(format!("{id}.json")), "{oops").unwrap();
        assert_eq!(
            store.load(id).unwrap_err().to_string(),
            format!("record {id} is not valid JSON")
        );
        fs::write(store.dir.join(format!("{id}.json")), "[1]").unwrap();
        assert_eq!(
            store.load(id).unwrap_err().to_string(),
            format!("record {id} is not an object")
        );
        assert!(store.get(id).is_err());
    }

    #[test]
    fn only_lower_case_json_files_are_records() {
        assert_eq!(record_id("a.json"), Some("a"));
        assert_eq!(record_id(".json"), Some(""));
        assert_eq!(record_id("a.JSON"), None);
        assert_eq!(record_id("a.json.7.tmp"), None);
        assert_eq!(record_id("json"), None);
    }
}

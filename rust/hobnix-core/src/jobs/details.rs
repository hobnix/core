//! The new details of a core job (ADR 0038 JR4, N4, N5): `<id>.details` beside the record, readable by root only from its first byte.
//!
//! The name begins with `<id>.`, so retention removes it with the record, and it neither ends in `.json` nor is a name the writers of
//! 0.14 make (`tests/job-details-compat.sh` shows that they leave it alone). The record itself does not change.

use super::failure::{failed, strerror};
use super::job_id::valid_id;
use super::request::RequestId;
use super::store::{Store, remove_leftover};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The new job details of a core job (ADR 0038 JR4, N4): in `<id>.details`, mode 0600, never a password. The record does not change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Details {
    /// The layout of this file: 1.
    pub version: i64,
    /// The operation's name, such as `instance start`.
    pub operation: String,
    /// The input as the operation reads it (an `ops::Change::Input` written as JSON; it cannot hold a `Secret`).
    pub input: serde_json::Value,
    /// The stored plan (`ops::Plan` as JSON: steps, confirm, facts).
    pub plan: serde_json::Value,
    /// Each target as `{"resource": "instance:*", "access": "changes"}`.
    pub targets: Vec<DetailTarget>,
    /// The request id that started it, when the front end sent one (JR5).
    pub request_id: Option<RequestId>,
    /// True when the change declares a push on success: a long job, whose failure always pushes (JR23). Missing in a file of an
    /// earlier build, which reads as false.
    #[serde(default)]
    pub long: bool,
    /// True for a change that can destroy data: its failure always pushes (JR23). Missing in an earlier file: false.
    #[serde(default)]
    pub destructive: bool,
    /// `{"word": "safe-to-repeat"}` or `{"word": "inspect-first", "how": "..."}` (OP12).
    pub after_interrupt: AfterInterruptNote,
    /// Keys this code does not know (a newer writer): kept, written after the known ones.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// One target of a core job: what it touches and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailTarget {
    /// The resource, such as `instance:nextcloud` or `instance:*`.
    pub resource: String,
    /// How the job uses it, such as `changes` or `reads`.
    pub access: String,
    /// Keys this code does not know (a newer writer): kept, written after the known ones.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// What to do when the job was interrupted (ADR 0036 OP12), as plain words: the operation's own type is converted to this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AfterInterruptNote {
    /// `safe-to-repeat` or `inspect-first`.
    pub word: String,
    /// What to look at first; only with `inspect-first`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
    /// Keys this code does not know (a newer writer): kept, written after the known ones.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// A new file that only its owner can read or write: the mode is set when it is made, so no byte is ever readable by others.
/// Fails when the name exists.
pub(super) fn create_private(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Fill the new file: all of its bytes, then fsync.
fn write_whole(mut file: fs::File, details: &Details) -> std::io::Result<()> {
    let mut text = serde_json::to_string_pretty(details).map_err(std::io::Error::other)?;
    text.push('\n');
    file.write_all(text.as_bytes())?;
    file.flush()?;
    file.sync_all()
}

/// Atomic write of a private file: a new temporary file, fsync, rename. The temporary file is gone afterwards.
fn replace_private(path: &Path, temporary: &Path, details: &Details) -> std::io::Result<()> {
    // a failure here means the temporary file is not ours: nothing to remove
    let file = create_private(temporary)?;
    let written = write_whole(file, details).and_then(|()| fs::rename(temporary, path));
    if written.is_err() {
        remove_leftover(temporary);
    }
    written
}

/// `<path>.<pid>.<n>.part`: never `.tmp`, the ending the writers of 0.14 use for their own files (N5).
fn part_path(path: &Path, number: u64) -> PathBuf {
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(format!(".{}.{number}.part", std::process::id()));
    PathBuf::from(temporary)
}

fn cannot_write(error: std::io::Error) -> Error {
    failed(format!("cannot write job details: {}", strerror(&error))).because(error)
}

impl Store {
    /// `<dir>/<id>.details`.
    pub(super) fn details_path(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err(failed("bad job id"));
        }
        Ok(self.dir.join(format!("{id}.details")))
    }

    /// Write the details of the job `id`, mode 0600 from the first byte, replacing earlier ones in one step.
    ///
    /// # Errors
    /// `Failed` for a bad job id, a job without a record, and a file that cannot be written.
    pub fn save_details(&self, id: &str, details: &Details) -> Result<()> {
        // two threads of one process must not want the same temporary file
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let path = self.details_path(id)?;
        if !self.path_of(id)?.is_file() {
            return Err(failed(format!("no record for job {id}")));
        }
        let temporary = part_path(&path, NUMBER.fetch_add(1, Ordering::Relaxed));
        replace_private(&path, &temporary, details).map_err(cannot_write)
    }

    /// Read the details of the job `id`; None when it has none.
    ///
    /// # Errors
    /// `Failed` for a bad job id, a file that cannot be read, and one that does not hold details (see [`DetailsFault`]).
    pub fn load_details(&self, id: &str) -> Result<Option<Details>> {
        let Some(bytes) = self.read_details(id)? else {
            return Ok(None);
        };
        parse_details(id, &bytes)
            .map(Some)
            .map_err(|fault| failed(fault.to_string()).because(fault))
    }

    /// As [`Store::load_details`], but a file that does not hold details counts as none; one that cannot be read is still an error.
    pub(super) fn load_valid_details(&self, id: &str) -> Result<Option<Details>> {
        let Some(bytes) = self.read_details(id)? else {
            return Ok(None);
        };
        Ok(parse_details(id, &bytes).ok())
    }

    /// The bytes of `<id>.details`, at most [`DETAILS_BYTES`]; None when there is no such file.
    fn read_details(&self, id: &str) -> Result<Option<Vec<u8>>> {
        let path = self.details_path(id)?;
        let cannot_read = |error: std::io::Error| {
            failed(format!(
                "cannot read job details {id}: {}",
                strerror(&error)
            ))
            .because(error)
        };
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(cannot_read(error)),
        };
        // one byte more than allowed tells a file at the limit from a longer one, without reading the rest
        let mut bytes = Vec::new();
        file.take(DETAILS_BYTES.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(cannot_read)?;
        if u64::try_from(bytes.len()).map_or(true, |length| length > DETAILS_BYTES) {
            let fault = DetailsFault::TooLarge { id: id.to_string() };
            return Err(failed(fault.to_string()).because(fault));
        }
        Ok(Some(bytes))
    }
}

/// The largest details file that is read. Input and plan are a few kilobytes; anything near this is not a file this code wrote.
pub const DETAILS_BYTES: u64 = 1024 * 1024;

/// The layout of the details file this code reads and writes.
pub const DETAILS_VERSION: i64 = 1;

/// Why a details file does not hold details this code can use.
#[derive(Debug)]
pub enum DetailsFault {
    /// Longer than [`DETAILS_BYTES`].
    TooLarge {
        /// The job.
        id: String,
    },
    /// Not JSON, or not the layout of [`Details`].
    NotJson {
        /// The job.
        id: String,
        /// What the parser said.
        cause: serde_json::Error,
    },
    /// A `version` this code does not know (a newer writer): never guessed at.
    UnknownVersion {
        /// The job.
        id: String,
        /// The version in the file.
        version: i64,
    },
}

impl std::fmt::Display for DetailsFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DetailsFault::TooLarge { id } => write!(f, "job details {id} are too large"),
            DetailsFault::NotJson { id, .. } => write!(f, "job details {id} are not valid JSON"),
            DetailsFault::UnknownVersion { id, version } => {
                write!(f, "job details {id} have the unknown version {version}")
            }
        }
    }
}

impl std::error::Error for DetailsFault {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DetailsFault::NotJson { cause, .. } => Some(cause),
            DetailsFault::TooLarge { .. } | DetailsFault::UnknownVersion { .. } => None,
        }
    }
}

/// The details in `bytes`, when they are JSON of the known version.
fn parse_details(id: &str, bytes: &[u8]) -> std::result::Result<Details, DetailsFault> {
    let details: Details =
        serde_json::from_slice(bytes).map_err(|cause| DetailsFault::NotJson {
            id: id.to_string(),
            cause,
        })?;
    if details.version != DETAILS_VERSION {
        return Err(DetailsFault::UnknownVersion {
            id: id.to_string(),
            version: details.version,
        });
    }
    Ok(details)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::KEEP_COUNT;
    use crate::jobs::test_support::{FakeSystem, TemporaryDirectory, new_job, sample_details};
    use serde_json::{Value, json};
    use std::time::{Duration, SystemTime};

    /// The names of everything in the directory of the store, sorted.
    fn files(store: &Store) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&store.dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn no_part_file(store: &Store) -> bool {
        files(store).iter().all(|name| {
            Path::new(name)
                .extension()
                .is_none_or(|ending| ending != "part")
        })
    }

    #[test]
    fn details_round_trip_and_keep_unknown_keys() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-x-1");
        assert_eq!(store.load_details(&id).unwrap(), None);
        let plain = sample_details(Some("click-1"), json!({"name": "web"}));
        store.save_details(&id, &plain).unwrap();
        let path = store.details_path(&id).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("\"how\""));
        let mut details = plain.clone();
        details.after_interrupt.word = "inspect-first".to_string();
        details.after_interrupt.how = Some("look at the pool".to_string());
        store.save_details(&id, &details).unwrap();
        assert_eq!(store.load_details(&id).unwrap(), Some(details));
        let mut newer: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        newer["newer"] = json!({"a": 1});
        newer["targets"][0]["since"] = json!(2);
        newer["after_interrupt"]["why"] = json!("x");
        fs::write(&path, serde_json::to_vec(&newer).unwrap()).unwrap();
        let read = store.load_details(&id).unwrap().unwrap();
        store.save_details(&id, &read).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.ends_with("  \"newer\": {\n    \"a\": 1\n  }\n}\n"),
            "{text}"
        );
        let again: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(again["targets"][0]["since"], 2);
        assert_eq!(again["after_interrupt"]["why"], "x");
        fs::write(&path, "{oops").unwrap();
        assert_eq!(
            store.load_details(&id).unwrap_err().to_string(),
            format!("job details {id} are not valid JSON")
        );
    }

    #[cfg(unix)]
    #[test]
    fn details_are_root_only_from_the_first_byte() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-x-1");
        let empty = store.dir.join("empty.part");
        drop(create_private(&empty).unwrap());
        assert_eq!(mode(&empty), 0o600);
        assert!(create_private(&empty).is_err(), "never an existing file");
        fs::remove_file(&empty).unwrap();
        store
            .save_details(&id, &sample_details(None, json!({})))
            .unwrap();
        assert_eq!(mode(&store.details_path(&id).unwrap()), 0o600);
        assert_eq!(mode(&store.dir), 0o755);
        assert!(no_part_file(&store));
    }

    #[test]
    fn details_are_no_record() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-gone-1");
        store.run(&id).unwrap();
        store
            .save_details(&id, &sample_details(None, json!({})))
            .unwrap();
        assert_eq!(store.record_file_names().unwrap(), [format!("{id}.json")]);
        assert_eq!(store.find_unit("hs-job-gone-1").unwrap(), id);
        store.retention();
        assert_eq!(store.record_file_names().unwrap().len(), 1);
        assert!(store.details_path(&id).unwrap().exists());
        let system = FakeSystem {
            alive: vec![],
            boot: None,
        };
        let reconciled = store.reconcile(&system);
        assert_eq!(reconciled.lines.len(), 1);
        assert!(reconciled.errors.is_empty(), "{:?}", reconciled.errors);
    }

    /// The bytes and the mode of a file.
    fn snapshot(path: &Path) -> (Vec<u8>, fs::Permissions) {
        (
            fs::read(path).unwrap(),
            fs::metadata(path).unwrap().permissions(),
        )
    }

    /// The keys of a record file, in their order.
    fn record_keys(store: &Store, id: &str) -> Vec<String> {
        let text = fs::read(store.path_of(id).unwrap()).unwrap();
        let value: serde_json::Map<String, Value> = serde_json::from_slice(&text).unwrap();
        value.keys().cloned().collect()
    }

    #[test]
    fn record_writes_leave_the_details_alone() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-gone-1");
        let skipped = new_job(&store, "hs-job-skip-1");
        for job in [&id, &skipped] {
            store
                .save_details(job, &sample_details(None, json!({})))
                .unwrap();
        }
        let keys = record_keys(&store, &id);
        let before = [&id, &skipped].map(|job| snapshot(&store.details_path(job).unwrap()));
        store.run(&id).unwrap();
        store.step(&id, 1, 3, "first").unwrap();
        store.progress(&id, 5, 10, "files").unwrap();
        store.cancel(&id, "bob", true).unwrap();
        store.uncancel(&id).unwrap();
        store.skip(&skipped, "Already running").unwrap();
        let system = FakeSystem {
            alive: vec![],
            boot: None,
        };
        assert_eq!(store.reconcile(&system).lines.len(), 1);
        store.finish(&id, 0).unwrap();
        let after = [&id, &skipped].map(|job| snapshot(&store.details_path(job).unwrap()));
        assert_eq!(before, after);
        assert_eq!(record_keys(&store, &id), keys);
        assert_eq!(record_keys(&store, &skipped), keys);
    }

    #[test]
    fn retention_removes_the_details_with_the_record() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let waiting = new_job(&store, "hs-job-w-2");
        store.run(&waiting).unwrap();
        let question = crate::jobs::Question {
            seq: 1,
            key: "K",
            label: "L",
            kind: "text",
            attempt: 1,
            ..Default::default()
        };
        store.wait(&waiting, &question).unwrap();
        let done = new_job(&store, "hs-job-w-3");
        store.run(&done).unwrap();
        store.finish(&done, 0).unwrap();
        let old = SystemTime::now() - Duration::from_hours(40 * 24);
        for job in [&waiting, &done] {
            store
                .save_details(job, &sample_details(None, json!({})))
                .unwrap();
            let file = fs::File::options()
                .write(true)
                .open(store.path_of(job).unwrap())
                .unwrap();
            file.set_modified(old).unwrap();
        }
        let kept = snapshot(&store.details_path(&waiting).unwrap());
        for _ in 0..KEEP_COUNT {
            new_job(&store, "hs-job-fill");
        }
        assert!(!store.details_path(&done).unwrap().exists());
        assert!(!store.path_of(&done).unwrap().exists());
        assert_eq!(snapshot(&store.details_path(&waiting).unwrap()), kept);
    }

    #[test]
    fn details_need_their_record() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let details = sample_details(None, json!({}));
        let id = "20240101-120000-gone-abcd";
        assert_eq!(
            store.save_details(id, &details).unwrap_err().to_string(),
            format!("no record for job {id}")
        );
        assert_eq!(
            store
                .save_details("nope", &details)
                .unwrap_err()
                .to_string(),
            "bad job id"
        );
        assert_eq!(
            store.load_details("nope").unwrap_err().to_string(),
            "bad job id"
        );
    }

    #[test]
    fn details_of_an_unknown_size_or_version_are_refused() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-x-1");
        let path = store.details_path(&id).unwrap();
        let refused_as = |text: &str, kind: &str| {
            let error = store.load_details(&id).unwrap_err();
            assert!(matches!(error, Error::Failed(_)));
            assert_eq!(error.to_string(), text);
            let source = std::error::Error::source(&error).unwrap();
            let fault = source.downcast_ref::<DetailsFault>().unwrap();
            assert!(format!("{fault:?}").starts_with(kind), "{fault:?}");
        };
        let mut newer = sample_details(None, json!({}));
        newer.version = 2;
        fs::write(&path, serde_json::to_vec(&newer).unwrap()).unwrap();
        refused_as(
            &format!("job details {id} have the unknown version 2"),
            "UnknownVersion",
        );
        assert_eq!(store.load_valid_details(&id).unwrap(), None);
        let at_the_limit = usize::try_from(DETAILS_BYTES).unwrap();
        let mut padded = serde_json::to_vec(&sample_details(None, json!({}))).unwrap();
        padded.resize(at_the_limit, b' ');
        fs::write(&path, &padded).unwrap();
        assert!(
            store.load_details(&id).unwrap().is_some(),
            "exactly the limit is read"
        );
        padded.push(b' ');
        fs::write(&path, &padded).unwrap();
        let too_large = format!("job details {id} are too large");
        refused_as(&too_large, "TooLarge");
        // a sparse terabyte: only the first bytes beyond the limit are read
        let huge = fs::File::options().write(true).open(&path).unwrap();
        huge.set_len(1 << 40).unwrap();
        drop(huge);
        refused_as(&too_large, "TooLarge");
        fs::write(&path, "{oops").unwrap();
        refused_as(&format!("job details {id} are not valid JSON"), "NotJson");
        assert_eq!(store.load_valid_details(&id).unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn details_that_cannot_be_read_are_an_error_even_when_valid_ones_are_asked_for() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-x-1");
        fs::create_dir(store.details_path(&id).unwrap()).unwrap();
        let error = store.load_valid_details(&id).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with(&format!("cannot read job details {id}: ")),
            "{error}"
        );
    }

    #[test]
    fn a_failed_details_write_ends_the_job_failed() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = new_job(&store, "hs-job-x-1");
        fs::create_dir(store.details_path(&id).unwrap()).unwrap();
        let error = store
            .save_details_or_end(&id, &sample_details(None, json!({})))
            .unwrap_err();
        assert!(matches!(error, Error::Failed(_)));
        assert!(
            error.to_string().starts_with("cannot write job details: "),
            "{error}"
        );
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("failed"));
        assert!(record.ended.is_some());
        let reason = record.error.unwrap();
        assert_eq!(reason.category, "details");
        assert_eq!(reason.message, "cannot write job details");
        assert!(no_part_file(&store));
    }
}

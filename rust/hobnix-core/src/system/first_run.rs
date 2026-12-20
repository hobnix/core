//! The state of the first setup (`first-run.json`, ADR 0022; `scripts/first_run.py` `wizard` and `wizard-done`): whether the web wizard after
//! the password is still to be shown, and the one write that closes it.
//!
//! The file has more than one writer: the daemon sets it up under a `flock` on `first-run.json.lock` beside it, and so does this adapter, so
//! that two writers never read the same record and overwrite each other. `first_run.py` has a lock of its process only; it never
//! writes a record in the state `done` that is open except through its own `wizard-done`, which this change replaces.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use serde_json::Value;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Whether the wizard after the first password is still to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wizard {
    /// No setup on this server, or it is not done yet.
    None,
    /// The setup is done and the wizard is still to be shown.
    Open,
    /// The wizard was shown (or the server was set up before there was one).
    Done,
}

impl Wizard {
    /// The word `first_run.py wizard` prints.
    pub fn word(self) -> &'static str {
        match self {
            Wizard::None => "none",
            Wizard::Open => "open",
            Wizard::Done => "done",
        }
    }
}

/// The file of the first setup.
pub trait FirstRun: fmt::Debug + Send + Sync {
    /// Read. The state of the wizard as `FirstRun.wizard` answers it: a file that is not there, cannot be read, is not a record in the state
    /// `pending` or `done`, or is not done yet is `None`; a done record counts as done unless its field `wizard` is `open`.
    ///
    /// # Errors
    /// None today; the answer is the state.
    fn wizard(&self) -> Result<Wizard, SystemError>;

    /// Change. Closes the wizard: under the lock of the file, a record that is done and open gets `wizard` = `done`, written whole to a
    /// temporary file beside it (mode 0600) and renamed over it. Gives whether it was open; any other state is left alone.
    ///
    /// # Errors
    /// `NotFound` when the lock cannot be made; `Refused` when the lock cannot be taken or the record cannot be written.
    fn close_wizard(&self) -> Result<bool, SystemError>;
}

/// The [`FirstRun`] of this machine.
#[derive(Debug)]
pub(crate) struct FirstRunFile {
    path: Option<PathBuf>,
}

impl FirstRunFile {
    pub(crate) fn new(config: &Config) -> FirstRunFile {
        FirstRunFile {
            path: config.first_run_file(),
        }
    }
}

/// The record when it is a JSON object in the state `pending` or `done` (`FirstRun._read`).
fn record(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    matches!(
        value.get("state").and_then(Value::as_str),
        Some("pending" | "done")
    )
    .then_some(value)
}

/// The wizard state of a record.
fn wizard_of(record: Option<&Value>) -> Wizard {
    let Some(record) = record else {
        return Wizard::None;
    };
    if record.get("state").and_then(Value::as_str) != Some("done") {
        return Wizard::None;
    }
    match record.get("wizard").and_then(Value::as_str) {
        Some("open") => Wizard::Open,
        _ => Wizard::Done,
    }
}

static TEMPORARY: AtomicU32 = AtomicU32::new(0);

fn file_error(
    action: &'static str,
    path: &Path,
    kind: SystemErrorKind,
    cause: impl std::error::Error + Send + Sync + 'static,
) -> SystemError {
    SystemError::new(
        SystemName::FirstRun,
        action,
        path.display().to_string(),
        kind,
    )
    .because(cause)
}

/// Writes `record` beside `path` and renames it over it.
fn write_record(path: &Path, record: &Value) -> Result<(), SystemError> {
    let refused =
        |error: std::io::Error| file_error("write", path, SystemErrorKind::Refused, error);
    let text = serde_json::to_vec(record)
        .map_err(|error| file_error("write", path, SystemErrorKind::Unparsable, error))?;
    let number = TEMPORARY.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!(".first-run-{}-{number}", std::process::id()));
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| file.write_all(&text).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&temporary, path));
    written.map_err(|error| {
        fs::remove_file(&temporary).unwrap_or_default();
        refused(error)
    })
}

impl FirstRun for FirstRunFile {
    fn wizard(&self) -> Result<Wizard, SystemError> {
        let found = self.path.as_deref().and_then(record);
        Ok(wizard_of(found.as_ref()))
    }

    fn close_wizard(&self) -> Result<bool, SystemError> {
        let Some(path) = self.path.as_deref() else {
            return Ok(false);
        };
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(path.with_extension("json.lock"))
            .map_err(|error| file_error("lock", path, SystemErrorKind::NotFound, error))?;
        lock.lock()
            .map_err(|error| file_error("lock", path, SystemErrorKind::Refused, error))?;
        let Some(mut found) = record(path) else {
            return Ok(false);
        };
        if wizard_of(Some(&found)) != Wizard::Open {
            return Ok(false);
        }
        if let Some(fields) = found.as_object_mut() {
            fields.insert("wizard".to_owned(), Value::from("done"));
        }
        write_record(path, &found)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests;

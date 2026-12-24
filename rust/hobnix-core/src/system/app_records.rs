//! The records of the apps (ADR 0036 SA1): the files `apps/<instance>.toml` of the state folder, where `scripts/app_version.py` keeps the update
//! policy of an app, and the setting that switches automatic updates on. A record is read as the script reads it; only these two are asked.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// A record is a few lines; a file larger than this is not read.
const FILE_LIMIT: u64 = 4 << 20;

/// The records of the apps.
pub trait AppRecords: fmt::Debug + Send + Sync {
    /// Read. The text of the record of `instance`; None when it is not there. A name of another shape than an instance's has none.
    ///
    /// # Errors
    /// `Unparsable` when the file is there but is no UTF-8 text, `Refused` when it cannot be read.
    fn record_text(&self, instance: &str) -> Result<Option<String>, SystemError>;

    /// Read. Whether a record file exists (`os.path.isfile`: a link to a file counts).
    ///
    /// # Errors
    /// None today.
    fn has_record(&self, instance: &str) -> Result<bool, SystemError>;
}

/// The [`AppRecords`] of this machine: files.
#[derive(Debug)]
pub(crate) struct AppRecordFiles {
    state: PathBuf,
}

impl AppRecordFiles {
    pub(crate) fn new(config: &Config) -> AppRecordFiles {
        AppRecordFiles {
            state: config.state_folder().clone(),
        }
    }

    fn folder(&self) -> PathBuf {
        self.state.join("apps")
    }

    /// The record file of an instance named like `^[A-Za-z0-9][A-Za-z0-9._-]{0,60}$`; None for any other name, which never makes a path.
    fn record_of(&self, instance: &str) -> Option<PathBuf> {
        is_instance(instance).then(|| self.folder().join(format!("{instance}.toml")))
    }
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]{0,60}$`.
pub(crate) fn is_instance(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && name.len() <= 61
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn refused(file: &Path, detail: &str) -> SystemError {
    SystemError::new(
        SystemName::AppRecords,
        "read",
        file.display().to_string(),
        SystemErrorKind::Refused,
    )
    .with_detail(detail)
}

impl AppRecords for AppRecordFiles {
    fn record_text(&self, instance: &str) -> Result<Option<String>, SystemError> {
        let Some(file) = self.record_of(instance) else {
            return Ok(None);
        };
        let Ok(handle) = fs::File::open(&file) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(handle, FILE_LIMIT), &mut bytes)
            .map_err(|error| refused(&file, &error.to_string()))?;
        String::from_utf8(bytes).map(Some).map_err(|_| {
            SystemError::new(
                SystemName::AppRecords,
                "read",
                file.display().to_string(),
                SystemErrorKind::Unparsable,
            )
        })
    }

    fn has_record(&self, instance: &str) -> Result<bool, SystemError> {
        Ok(self.record_of(instance).is_some_and(|file| file.is_file()))
    }
}

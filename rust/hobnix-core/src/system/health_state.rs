//! The state files of the health check, read only (ADR 0036 SA1): `/var/lib/hs/health-ack`, the list of problems somebody acknowledged
//! (`hs health ack`), and the clock that decides when an acknowledgement has ended. `health.state` and `health-since` follow with the checks.

use super::config::Config;
use super::error::SystemError;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A marker file holds a number; a longer file is not read further.
const MARKER_LIMIT: usize = 4096;

const DEFAULT_ACK_FILE: &str = "/var/lib/hs/health-ack";
/// The list is a few lines; a file larger than this is not read.
const FILE_LIMIT: u64 = 4 << 20;

/// The state of the health check.
pub trait HealthState: fmt::Debug + Send + Sync {
    /// Read. The text of the list of acknowledgements; None when it is missing or cannot be read.
    ///
    /// # Errors
    /// None today.
    fn acknowledgements_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. Seconds since 1970 (`date +%s`).
    ///
    /// # Errors
    /// None today.
    fn now_seconds(&self) -> Result<u64, SystemError>;

    /// Read. The time the checks count from: `HS_NOW` when it is set (the test knob of scripts/health-check.sh), else [`HealthState::now_seconds`].
    ///
    /// # Errors
    /// None today.
    fn check_seconds(&self) -> Result<i64, SystemError>;

    /// Read. Whether the marker `storage-locked` is in the runtime folder: encrypted storage waits for its passphrase.
    ///
    /// # Errors
    /// None today.
    fn is_storage_locked(&self) -> Result<bool, SystemError>;

    /// Read. The text of the state of the last backup (`backup.state`); None when there is no such file.
    ///
    /// # Errors
    /// None today.
    fn backup_state_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of the state of the disk self-tests (`selftest.state`); None when there is no such file.
    ///
    /// # Errors
    /// None today.
    fn selftest_state_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The files in the folder of the disks taken out by hand (`detached`), by name in the order of the bytes, with what is in them.
    ///
    /// # Errors
    /// None today.
    fn detached_files(&self) -> Result<Vec<MarkerFile>, SystemError>;

    /// Read. The files in the folder of the recoveries (`recovering`), by name in the order of the bytes, with when each was last changed.
    ///
    /// # Errors
    /// None today.
    fn recovery_files(&self) -> Result<Vec<MarkerFile>, SystemError>;
}

/// A file of a folder of markers, as a check reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerFile {
    /// The file name.
    pub name: String,
    /// What is in it up to the first 4096 bytes, without trailing newlines (`$(cat file)`); empty when it cannot be read.
    pub text: String,
    /// When it was last changed, in seconds since 1970 (`stat -c %Y`); None when that cannot be told.
    pub changed: Option<i64>,
}

/// The [`HealthState`] of this machine.
#[derive(Debug)]
pub(crate) struct HealthFiles {
    acknowledgements: PathBuf,
    run_folder: PathBuf,
    backup_state: PathBuf,
    selftest_state: PathBuf,
    detached_folder: PathBuf,
    recovery_folder: PathBuf,
    now: Option<i64>,
}

impl HealthFiles {
    /// `HS_ACK_FILE`, `HS_RUN_DIR`, `HS_BACKUP_STATE`, `HS_SELFTEST_STATE`, `HS_RECOVER_DIR` and `HS_NOW` are the test knobs of the scripts.
    pub(crate) fn new(config: &Config) -> HealthFiles {
        let state = config.state_folder();
        HealthFiles {
            acknowledgements: PathBuf::from(
                config.filled("HS_ACK_FILE").unwrap_or(DEFAULT_ACK_FILE),
            ),
            run_folder: PathBuf::from(config.filled("HS_RUN_DIR").unwrap_or("/run/hs")),
            backup_state: PathBuf::from(
                config
                    .filled("HS_BACKUP_STATE")
                    .unwrap_or("/var/lib/hs/backup.state"),
            ),
            selftest_state: PathBuf::from(
                config
                    .filled("HS_SELFTEST_STATE")
                    .unwrap_or("/var/lib/hs/selftest.state"),
            ),
            detached_folder: state.join("detached"),
            recovery_folder: config
                .filled("HS_RECOVER_DIR")
                .map_or_else(|| state.join("recovering"), PathBuf::from),
            now: config.filled("HS_NOW").and_then(|text| text.parse().ok()),
        }
    }
}

impl HealthState for HealthFiles {
    fn acknowledgements_text(&self) -> Result<Option<String>, SystemError> {
        let Ok(file) = fs::File::open(&self.acknowledgements) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        let read =
            std::io::Read::read_to_end(&mut std::io::Read::take(file, FILE_LIMIT), &mut bytes);
        Ok(read
            .ok()
            .map(|_| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn now_seconds(&self) -> Result<u64, SystemError> {
        Ok(SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()))
    }

    fn check_seconds(&self) -> Result<i64, SystemError> {
        match self.now {
            Some(now) => Ok(now),
            None => Ok(i64::try_from(self.now_seconds()?).unwrap_or(i64::MAX)),
        }
    }

    fn is_storage_locked(&self) -> Result<bool, SystemError> {
        // `[ -e file ]`
        Ok(fs::metadata(self.run_folder.join("storage-locked")).is_ok())
    }

    fn backup_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(regular_file_text(&self.backup_state))
    }

    fn selftest_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(regular_file_text(&self.selftest_state))
    }

    fn detached_files(&self) -> Result<Vec<MarkerFile>, SystemError> {
        Ok(marker_files(&self.detached_folder))
    }

    fn recovery_files(&self) -> Result<Vec<MarkerFile>, SystemError> {
        Ok(marker_files(&self.recovery_folder))
    }
}

/// The text of a regular file (`[ -f file ]`, also behind a link); None when it is no file or cannot be read.
fn regular_file_text(path: &Path) -> Option<String> {
    if !fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The regular files of a folder that `for f in folder/*` finds (no name that starts with a dot), in the order of the bytes.
fn marker_files(folder: &Path) -> Vec<MarkerFile> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<MarkerFile> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let path = entry.path();
            let meta = fs::metadata(&path).ok().filter(fs::Metadata::is_file)?;
            (!name.starts_with('.')).then(|| MarkerFile {
                name,
                text: fs::read(&path)
                    .map(|bytes| {
                        let limited = bytes.get(..MARKER_LIMIT).unwrap_or(&bytes);
                        String::from_utf8_lossy(limited)
                            .trim_end_matches('\n')
                            .to_string()
                    })
                    .unwrap_or_default(),
                changed: meta
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok()),
            })
        })
        .collect();
    files.sort_by(|left, right| left.name.cmp(&right.name));
    files
}

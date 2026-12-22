//! The marker files of the automatic mitigation of the health check (`scripts/health-check.sh`, ADR 0038): read only here, the script writes them.

use crate::system::config::Config;
use std::fs;
use std::path::{Path, PathBuf};

/// What the marker files say; None where a file is not there (or does not pass the test the script makes of it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MitigationMarks {
    /// `mitigation-frozen`, readable: the pools that are almost full.
    pub frozen: Option<String>,
    /// `incident-paused`, not empty (`-s`): the apps that were paused, a name a line.
    pub paused_apps: Option<String>,
    /// `mitigation-blocked`, readable: the pools, then a name and its holder a line.
    pub blocked: Option<String>,
    /// `incident-unlisted` in the runtime folder, not empty: the apps that were paused but could not be listed.
    pub unlisted: Option<String>,
    /// `mitigation-backup`, readable: the disk key that started the backup.
    pub backup: Option<String>,
    /// The pause of the bulk jobs (`HS_BULK_PAUSE`, else `/run/hs-bulk.paused`), a regular file; empty when it cannot be read.
    pub bulk_pause: Option<String>,
}

/// Where the markers are.
#[derive(Debug)]
pub(super) struct MarkPaths {
    frozen: PathBuf,
    paused_apps: PathBuf,
    blocked: PathBuf,
    unlisted: PathBuf,
    backup: PathBuf,
    bulk_pause: PathBuf,
}

impl MarkPaths {
    /// `HS_STATE_DIR`, `HS_INCIDENT_PAUSED`, `HS_RUN_DIR` and `HS_BULK_PAUSE` are the test knobs of the script.
    pub(super) fn new(config: &Config) -> MarkPaths {
        let state = config.state_folder();
        MarkPaths {
            frozen: state.join("mitigation-frozen"),
            paused_apps: config
                .filled("HS_INCIDENT_PAUSED")
                .map_or_else(|| state.join("incident-paused"), PathBuf::from),
            blocked: state.join("mitigation-blocked"),
            unlisted: PathBuf::from(config.filled("HS_RUN_DIR").unwrap_or("/run/hs"))
                .join("incident-unlisted"),
            backup: state.join("mitigation-backup"),
            bulk_pause: PathBuf::from(
                config
                    .filled("HS_BULK_PAUSE")
                    .unwrap_or("/run/hs-bulk.paused"),
            ),
        }
    }

    pub(super) fn pause_path(&self) -> &Path {
        &self.bulk_pause
    }

    pub(super) fn read(&self) -> MitigationMarks {
        MitigationMarks {
            frozen: text_of(&self.frozen),
            paused_apps: text_of(&self.paused_apps).filter(|text| !text.is_empty()),
            blocked: text_of(&self.blocked),
            unlisted: text_of(&self.unlisted).filter(|text| !text.is_empty()),
            backup: text_of(&self.backup),
            bulk_pause: fs::metadata(&self.bulk_pause)
                .is_ok_and(|meta| meta.is_file())
                .then(|| text_of(&self.bulk_pause).unwrap_or_default()),
        }
    }
}

/// The text of a regular file that can be read.
fn text_of(path: &Path) -> Option<String> {
    if !fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    fs::read(path)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

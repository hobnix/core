//! The state files of the health check, read only (ADR 0036 SA1): `/var/lib/hs/health-ack`, the list of problems somebody acknowledged
//! (`hs health ack`), and the clock that decides when an acknowledgement has ended. `health.state` and `health-since` follow with the checks.

use super::config::Config;
use super::error::SystemError;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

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
}

/// The [`HealthState`] of this machine.
#[derive(Debug)]
pub(crate) struct HealthFiles {
    acknowledgements: PathBuf,
}

impl HealthFiles {
    /// `HS_ACK_FILE` names another file (the test knob of scripts/health-ack.sh).
    pub(crate) fn new(config: &Config) -> HealthFiles {
        HealthFiles {
            acknowledgements: PathBuf::from(
                config.filled("HS_ACK_FILE").unwrap_or(DEFAULT_ACK_FILE),
            ),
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
}

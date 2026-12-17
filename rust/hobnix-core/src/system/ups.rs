//! The UPS (battery backup), read only (ADR 0036 SA1): its settings file `/etc/hs/ups` and the answer of NUT's `upsc`, as
//! `hs sys ups status` of scripts/ups.sh reads them.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const DEFAULT_CONF: &str = "/etc/hs/ups";
/// `upsc` gets 5 seconds, as `timeout 5` gives it in the script.
const TIME_LIMIT: Duration = Duration::from_secs(5);
const OUTPUT_LIMIT: usize = 1 << 20;
/// The settings file is two lines; a larger one is not read.
const CONF_LIMIT: u64 = 1 << 20;

/// The UPS.
pub trait Ups: fmt::Debug + Send + Sync {
    /// Read. The text of the settings file: None when there is no such file (no UPS is set up), an empty text when it exists and cannot
    /// be read.
    ///
    /// # Errors
    /// None today.
    fn settings_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. What `upsc <name>@localhost` prints; None when it fails, takes longer than 5 seconds or is not there.
    ///
    /// # Errors
    /// None today.
    fn variables(&self, name: &str) -> Result<Option<String>, SystemError>;
}

/// The [`Ups`] of this machine.
#[derive(Debug)]
pub(crate) struct UpsTool {
    settings: PathBuf,
    upsc: Option<Program>,
    search_path: OsString,
}

impl UpsTool {
    /// `HS_UPS_CONF` and `HS_UPSC` name another file and another `upsc` (the tests of the script use them).
    pub(crate) fn new(config: &Config) -> UpsTool {
        UpsTool {
            settings: PathBuf::from(config.filled("HS_UPS_CONF").unwrap_or(DEFAULT_CONF)),
            upsc: config.program(config.filled("HS_UPSC").unwrap_or("upsc")),
            search_path: config.search_path().to_os_string(),
        }
    }
}

impl Ups for UpsTool {
    fn settings_text(&self) -> Result<Option<String>, SystemError> {
        // `[ -f file ]`: a regular file, also behind a link
        if !fs::metadata(&self.settings).is_ok_and(|meta| meta.is_file()) {
            return Ok(None);
        }
        let Ok(file) = fs::File::open(&self.settings) else {
            return Ok(Some(String::new()));
        };
        let mut bytes = Vec::new();
        let read =
            std::io::Read::read_to_end(&mut std::io::Read::take(file, CONF_LIMIT), &mut bytes);
        Ok(Some(match read {
            Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(_) => String::new(),
        }))
    }

    fn variables(&self, name: &str) -> Result<Option<String>, SystemError> {
        let Some(program) = self.upsc.as_ref() else {
            return Ok(None);
        };
        let target = format!("{name}@localhost");
        let call = Call {
            program,
            args: &[&target],
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let Ok(finished) = process::run(&call, SystemName::Ups, "run", "upsc") else {
            return Ok(None);
        };
        if finished.code != Some(0) {
            return Ok(None);
        }
        Ok(Some(String::from_utf8_lossy(&finished.stdout).into_owned()))
    }
}

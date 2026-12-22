//! The list of things that run out on a date, read only (ADR 0036 SA1): the file `expiry` of the state folder that scripts/expiry.sh reads,
//! and the date of today, which the script gets from `date +%F`.

use super::config::Config;
use super::error::SystemError;
use super::error::SystemName;
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

mod write;

/// `date` answers at once; a hung one is stopped after this.
const TIME_LIMIT: Duration = Duration::from_secs(10);
const OUTPUT_LIMIT: usize = 1 << 10;
/// The list is a few lines; a file larger than this is not read.
const FILE_LIMIT: u64 = 4 << 20;

/// The list of expiry dates and the calendar.
pub trait Expiry: fmt::Debug + Send + Sync {
    /// Read. The text of the list file; None when it is missing or cannot be read.
    ///
    /// # Errors
    /// None today.
    fn list_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. Today as `YYYY-MM-DD` in the time zone of the server (`HS_EXPIRY_TODAY` stands in for it); None when it cannot be told.
    ///
    /// # Errors
    /// None today.
    fn today(&self) -> Result<Option<String>, SystemError>;

    /// Read. The path of the script that keeps the list (`HS_EXPIRY`, else `expiry.sh` of the scripts folder), as the plan names it in its
    /// command line.
    ///
    /// # Errors
    /// None today.
    fn script_path(&self) -> Result<String, SystemError>;

    /// Change. Writes `name`, `date` and `how` as the line of the entry, in place of a line of that name (`hs expiry add`): the folder is made,
    /// the new list is written to a staged file of mode 0644 and renamed over the old one. There is no lock (ADR 0035: as the script).
    ///
    /// # Errors
    /// `Refused` when the list cannot be written.
    fn set_entry(&self, name: &str, date: &str, how: &str) -> Result<(), SystemError>;

    /// Change. Takes the lines of `name` out of the list (`hs expiry remove`); false, and nothing written, when there is no such line.
    ///
    /// # Errors
    /// `Refused` when the list cannot be written.
    fn remove_entry(&self, name: &str) -> Result<bool, SystemError>;
}

/// The [`Expiry`] of this machine.
#[derive(Debug)]
pub(crate) struct ExpiryFile {
    file: PathBuf,
    script: Option<String>,
    today: Option<String>,
    date: Option<Program>,
    search_path: OsString,
    time_zone: Option<OsString>,
}

impl ExpiryFile {
    pub(crate) fn new(config: &Config) -> ExpiryFile {
        ExpiryFile {
            file: config.state_folder().join("expiry"),
            script: config.filled("HS_EXPIRY").map(str::to_string).or_else(|| {
                config
                    .scripts_folder()
                    .map(|folder| format!("{folder}/expiry.sh"))
            }),
            // `${HS_EXPIRY_TODAY:-$(date +%F)}`: an empty setting is no setting
            today: config.filled("HS_EXPIRY_TODAY").map(str::to_string),
            date: config.program("date"),
            search_path: config.search_path().to_os_string(),
            time_zone: config
                .named(["TZ"])
                .next()
                .map(|(_, value)| value.to_os_string()),
        }
    }
}

impl Expiry for ExpiryFile {
    fn list_text(&self) -> Result<Option<String>, SystemError> {
        let Ok(file) = fs::File::open(&self.file) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        let read =
            std::io::Read::read_to_end(&mut std::io::Read::take(file, FILE_LIMIT), &mut bytes);
        Ok(read
            .ok()
            .map(|_| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn script_path(&self) -> Result<String, SystemError> {
        Ok(self
            .script
            .clone()
            .unwrap_or_else(|| "expiry.sh".to_string()))
    }

    fn set_entry(&self, name: &str, date: &str, how: &str) -> Result<(), SystemError> {
        write::set_entry(&self.file, name, date, how)
    }

    fn remove_entry(&self, name: &str) -> Result<bool, SystemError> {
        write::remove_entry(&self.file, name)
    }

    fn today(&self) -> Result<Option<String>, SystemError> {
        if let Some(text) = &self.today {
            return Ok(Some(text.clone()));
        }
        let Some(program) = self.date.as_ref() else {
            return Ok(None);
        };
        let env: Vec<(&str, &std::ffi::OsStr)> = self
            .time_zone
            .iter()
            .map(|value| ("TZ", value.as_os_str()))
            .collect();
        let call = Call {
            program,
            args: &["+%F"],
            search_path: &self.search_path,
            env: &env,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let Ok(finished) = process::run(&call, SystemName::Expiry, "run", "date") else {
            return Ok(None);
        };
        let text = String::from_utf8_lossy(&finished.stdout);
        Ok(Some(text.trim_end_matches('\n').to_string()))
    }
}

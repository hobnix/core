//! What the routing of a push message reads from the machine (scripts/lib/notify-route.sh, scripts/lib/ntfy.sh): the quiet hours, the clock,
//! the messages the quiet hours held back and the name of the host. Read only (ADR 0036 SA1); nothing is held or sent here.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const TIME_LIMIT: Duration = Duration::from_secs(5);
const OUTPUT_LIMIT: usize = 4096;

/// The facts of the routing of a push message.
pub trait NotifyRoute: fmt::Debug + Send + Sync {
    /// Read. The quiet hours as the script reads them: `HS_QUIET_HOURS` when it is set (also empty), else the first line of the setting
    /// `quietHours`; empty when there are none.
    ///
    /// # Errors
    /// None today.
    fn quiet_hours(&self) -> Result<String, SystemError>;

    /// Read. The time of day as `HH:MM` (`HS_NOW_HM`, else `date +%H:%M`).
    ///
    /// # Errors
    /// None today.
    fn now_hm(&self) -> Result<String, SystemError>;

    /// Read. How many messages the quiet hours hold back (`*.msg` in the folder of the held messages).
    ///
    /// # Errors
    /// None today.
    fn held_count(&self) -> Result<usize, SystemError>;

    /// Read. The name of the host as the footer of a message says it: `NTFY_HOST`, else `hostname`, else `server`.
    ///
    /// # Errors
    /// None today.
    fn host_name(&self) -> Result<String, SystemError>;

    /// Read. The time of the footer of a message: `date '+%Y-%m-%d %H:%M'`.
    ///
    /// # Errors
    /// None today.
    fn footer_time(&self) -> Result<String, SystemError>;
}

/// The [`NotifyRoute`] of this machine.
#[derive(Debug)]
pub(crate) struct RouteFiles {
    quiet_knob: Option<String>,
    quiet_setting: PathBuf,
    now_knob: Option<String>,
    held_folder: PathBuf,
    host_knob: Option<String>,
    date: Option<Program>,
    hostname: Option<Program>,
    search_path: OsString,
}

impl RouteFiles {
    pub(crate) fn new(config: &Config) -> RouteFiles {
        RouteFiles {
            quiet_knob: config.text("HS_QUIET_HOURS").map(str::to_string),
            quiet_setting: config.settings_folder().join("quietHours"),
            now_knob: config.text("HS_NOW_HM").map(str::to_string),
            held_folder: config
                .filled("HS_HELD_DIR")
                .map_or_else(|| config.state_folder().join("notify-held"), PathBuf::from),
            host_knob: config.filled("NTFY_HOST").map(str::to_string),
            date: config.program("date"),
            hostname: config.program("hostname"),
            search_path: config.search_path().to_os_string(),
        }
    }

    /// What `program` prints with `args`, without the line breaks at its end; None when it cannot run or fails.
    fn printed(&self, program: Option<&Program>, args: &[&str]) -> Option<String> {
        let call = Call {
            program: program?,
            args,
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
        let finished = process::run(&call, SystemName::Notify, "run", "date").ok()?;
        (finished.code == Some(0)).then(|| {
            String::from_utf8_lossy(&finished.stdout)
                .trim_end_matches('\n')
                .to_string()
        })
    }
}

impl NotifyRoute for RouteFiles {
    fn quiet_hours(&self) -> Result<String, SystemError> {
        if let Some(knob) = &self.quiet_knob {
            return Ok(knob.clone());
        }
        Ok(fs::read(&self.quiet_setting)
            .ok()
            .map(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .split('\n')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .unwrap_or_default())
    }

    fn now_hm(&self) -> Result<String, SystemError> {
        if let Some(knob) = &self.now_knob {
            return Ok(knob.clone());
        }
        Ok(self
            .printed(self.date.as_ref(), &["+%H:%M"])
            .unwrap_or_default())
    }

    fn held_count(&self) -> Result<usize, SystemError> {
        Ok(fs::read_dir(&self.held_folder)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".msg"))
            .count())
    }

    fn host_name(&self) -> Result<String, SystemError> {
        Ok(self
            .host_knob
            .clone()
            .or_else(|| {
                self.printed(self.hostname.as_ref(), &[])
                    .filter(|name| !name.is_empty())
            })
            .unwrap_or_else(|| "server".to_string()))
    }

    fn footer_time(&self) -> Result<String, SystemError> {
        Ok(self
            .printed(self.date.as_ref(), &["+%Y-%m-%d %H:%M"])
            .unwrap_or_default())
    }
}

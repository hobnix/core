//! The journal of the server (ADR 0036 SA1): what `journalctl` prints, as the `hs sys logs` rows of scripts/logs.sh read it.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::time::Duration;

/// A read of at most 2000 lines of a busy journal; a hung `journalctl` is stopped after this.
const TIME_LIMIT: Duration = Duration::from_secs(30);
/// 2000 lines of the journal, with room for very long ones.
const OUTPUT_LIMIT: usize = 8 << 20;

/// The journal.
pub trait Journal: fmt::Debug + Send + Sync {
    /// Read. What `journalctl <arguments>` printed, whatever its exit code says (the shell ignores it too). Its error output is dropped.
    ///
    /// # Errors
    /// `NotFound` when `journalctl` cannot be started, `TimedOut`.
    fn printed(&self, arguments: &[String]) -> Result<String, SystemError>;
}

/// The [`Journal`] of this machine: `journalctl`, or the program `HS_JOURNALCTL` names.
#[derive(Debug)]
pub(crate) struct JournalTool {
    program: Option<Program>,
    search_path: OsString,
}

impl JournalTool {
    pub(crate) fn new(config: &Config) -> JournalTool {
        JournalTool {
            program: config.program(config.journalctl_name()),
            search_path: config.search_path().to_os_string(),
        }
    }
}

impl Journal for JournalTool {
    fn printed(&self, arguments: &[String]) -> Result<String, SystemError> {
        let Some(program) = self.program.as_ref() else {
            return Err(SystemError::new(
                SystemName::Journal,
                "run",
                "journalctl",
                SystemErrorKind::NotFound,
            ));
        };
        let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let call = Call {
            program,
            args: &words,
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
        let finished = process::run(&call, SystemName::Journal, "run", "journalctl")?;
        Ok(String::from_utf8_lossy(&finished.stdout).into_owned())
    }
}

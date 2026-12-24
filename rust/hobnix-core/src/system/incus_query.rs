//! The read-only question to the Incus client's API: `incus query <path>` (ADR 0036 SA9). Shared by the adapters that only read.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::{OsStr, OsString};
use std::time::Duration;

/// A slow Incus is not waited for longer than the web server waits for the read.
const TIME_LIMIT: Duration = Duration::from_secs(25);
const OUTPUT_LIMIT: usize = 4 << 20;

/// The client program of this machine, asked one API path at a time.
#[derive(Debug)]
pub(crate) struct IncusQuery {
    name: String,
    program: Option<Program>,
    search_path: OsString,
}

impl IncusQuery {
    pub(crate) fn new(config: &Config) -> IncusQuery {
        let client = config.incus_name().to_string();
        IncusQuery {
            program: config.program(&client),
            name: client,
            search_path: config.search_path().to_os_string(),
        }
    }

    /// The answer of `incus query <path>`.
    ///
    /// # Errors
    /// `NotFound` when the client cannot be started, `TimedOut`, `Exited` when it ends without success.
    pub(crate) fn run(&self, path: &str) -> Result<Vec<u8>, SystemError> {
        let program = self.program.as_ref().ok_or_else(|| {
            SystemError::new(
                SystemName::Incus,
                "query",
                &self.name,
                SystemErrorKind::NotFound,
            )
        })?;
        let args = ["query", path];
        let environment: Vec<(&str, &OsStr)> = Vec::new();
        let call = Call {
            program,
            args: &args,
            search_path: &self.search_path,
            env: &environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Incus, "query", path)?;
        if finished.code != Some(0) {
            return Err(SystemError::new(
                SystemName::Incus,
                "query",
                path,
                SystemErrorKind::Exited(finished.code),
            ));
        }
        Ok(finished.stdout)
    }
}

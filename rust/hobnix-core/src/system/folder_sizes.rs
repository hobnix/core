//! The size of a folder, read only (ADR 0036 SA2, SA6): `du -sb -- <path>`, the apparent size in bytes. The program counts, so that the
//! number is the one the shell code showed. A program that is not there, a path that cannot be read and an answer that is not a number all
//! mean "no size": the callers show `-`.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::path::Path;
use std::time::Duration;

/// A big instance has many files; the shell code had no limit, this one only ends a hanging disk.
const TIME_LIMIT: Duration = Duration::from_mins(30);
/// One number and the path again.
const OUTPUT_LIMIT: usize = 1 << 16;

/// The sizes of folders.
pub trait FolderSizes: fmt::Debug + Send + Sync {
    /// Read. The apparent bytes of `path` and all below it (`du -sb`), or None when the program or a number is not there or a part cannot
    /// be read.
    ///
    /// # Errors
    /// `TimedOut` when the program does not answer in time.
    fn apparent_bytes(&self, path: &Path) -> Result<Option<u64>, SystemError>;
}

/// The number before the first tab: all digits.
fn parse_size(answer: &[u8]) -> Option<u64> {
    let number = answer.split(|byte| *byte == b'\t').next()?;
    if number.is_empty() || !number.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(number).ok()?.parse().ok()
}

/// The [`FolderSizes`] of this machine: the `du` program.
#[derive(Debug)]
pub(crate) struct DuTool {
    du: Option<Program>,
    search_path: OsString,
}

impl DuTool {
    pub(crate) fn new(config: &Config) -> DuTool {
        DuTool {
            du: config.program("du"),
            search_path: config.search_path().to_os_string(),
        }
    }
}

impl FolderSizes for DuTool {
    fn apparent_bytes(&self, path: &Path) -> Result<Option<u64>, SystemError> {
        let Some(program) = self.du.as_ref() else {
            return Ok(None);
        };
        // the runner takes text; a path that is not text has no size here and the caller shows `-`
        let Some(target) = path.to_str() else {
            return Ok(None);
        };
        let args = ["-sb", "--", target];
        let call = Call {
            program,
            args: &args,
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
        let finished = match process::run(&call, SystemName::FolderSizes, "du", target) {
            Ok(finished) => finished,
            Err(error) if *error.kind() == SystemErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if finished.code != Some(0) || finished.is_stdout_cut {
            return Ok(None);
        }
        Ok(parse_size(&finished.stdout))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_before_the_tab_is_the_size() {
        assert_eq!(parse_size(b"4096\t/a folder\n"), Some(4096));
        assert_eq!(parse_size(b""), None);
        assert_eq!(parse_size(b"-\t/a\n"), None);
        assert_eq!(parse_size(b"99999999999999999999999\t/a\n"), None);
    }

    #[test]
    fn without_the_program_there_is_no_size() {
        let tool = DuTool {
            du: None,
            search_path: OsString::new(),
        };
        assert_eq!(tool.apparent_bytes(Path::new("/")).expect("no error"), None);
    }
}

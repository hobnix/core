//! ZFS, read only (ADR 0036 SA2, SA6): the space a dataset uses, from `zfs list -Hp -o used <dataset>`, and whether a dataset exists. A program that is not there,
//! a dataset that does not exist and an answer that is not a number all mean "no size": the callers show `-`.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::time::Duration;

/// A read has a time limit.
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// One number: no answer of `zfs list` for one dataset comes near it.
const OUTPUT_LIMIT: usize = 1 << 16;

/// The ZFS datasets.
pub trait Zfs: fmt::Debug + Send + Sync {
    /// Read. The bytes the dataset uses (`zfs list -Hp -o used`), or None when the program, the dataset or a number is not there.
    ///
    /// # Errors
    /// `TimedOut` when the program does not answer in time.
    fn used_bytes(&self, dataset: &str) -> Result<Option<u64>, SystemError>;

    /// Read. Whether the `zfs` program is installed (`command -v zfs`).
    fn is_installed(&self) -> bool;

    /// Read. Whether `zfs list -H -o name <dataset>` succeeds: the dataset exists. Nothing is created.
    ///
    /// # Errors
    /// `NotFound` without the program, `TimedOut` when it does not answer in time.
    fn dataset_exists(&self, dataset: &str) -> Result<bool, SystemError>;
}

/// A name that cannot be taken for an option or hold a control character.
fn is_safe_name(dataset: &str) -> bool {
    !dataset.is_empty() && !dataset.starts_with('-') && !dataset.chars().any(char::is_control)
}

/// The number in the text of `zfs list -Hp -o used`: all digits, after the trailing white space is cut. `-` and anything else is none.
fn parse_used(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    trimmed.parse().ok()
}

/// The [`Zfs`] of this machine: the `zfs` program.
#[derive(Debug)]
pub(crate) struct ZfsTool {
    zfs: Option<Program>,
    search_path: OsString,
}

impl ZfsTool {
    pub(crate) fn new(config: &Config) -> ZfsTool {
        ZfsTool {
            zfs: config.program("zfs"),
            search_path: config.search_path().to_os_string(),
        }
    }
}

impl Zfs for ZfsTool {
    fn used_bytes(&self, dataset: &str) -> Result<Option<u64>, SystemError> {
        let Some(program) = self.zfs.as_ref() else {
            return Ok(None);
        };
        if !is_safe_name(dataset) {
            return Ok(None);
        }
        let args = ["list", "-Hp", "-o", "used", dataset];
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
        let finished = match process::run(&call, SystemName::Zfs, "list", dataset) {
            Ok(finished) => finished,
            Err(error) if *error.kind() == SystemErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if finished.code != Some(0) || finished.is_stdout_cut {
            return Ok(None);
        }
        Ok(parse_used(&String::from_utf8_lossy(&finished.stdout)))
    }

    fn is_installed(&self) -> bool {
        self.zfs.is_some()
    }

    fn dataset_exists(&self, dataset: &str) -> Result<bool, SystemError> {
        let program = self.zfs.as_ref().ok_or_else(|| {
            SystemError::new(SystemName::Zfs, "list", dataset, SystemErrorKind::NotFound)
        })?;
        if !is_safe_name(dataset) {
            return Ok(false);
        }
        let args = ["list", "-H", "-o", "name", dataset];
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
        let finished = process::run(&call, SystemName::Zfs, "list", dataset)?;
        Ok(finished.code == Some(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_read_and_anything_else_is_none() {
        assert_eq!(parse_used("1234\n"), Some(1234));
        assert_eq!(parse_used(""), None);
        assert_eq!(parse_used("-\n"), None);
        assert_eq!(parse_used("abc"), None);
        assert_eq!(parse_used("12 34"), None);
        assert_eq!(parse_used("99999999999999999999999"), None);
    }

    #[test]
    fn a_name_that_could_be_an_option_is_not_asked() {
        assert!(is_safe_name("bulk/media"));
        assert!(!is_safe_name("-r"));
        assert!(!is_safe_name(""));
        assert!(!is_safe_name("bulk/a\nb"));
    }

    #[test]
    fn without_the_program_a_dataset_cannot_be_asked_for() {
        let tool = ZfsTool {
            zfs: None,
            search_path: OsString::new(),
        };
        assert!(!tool.is_installed());
        let error = tool.dataset_exists("bulk/shares/a").unwrap_err();
        assert_eq!(*error.kind(), SystemErrorKind::NotFound);
    }

    #[test]
    fn a_program_that_is_not_there_gives_none() {
        let tool = ZfsTool {
            zfs: None,
            search_path: OsString::new(),
        };
        assert_eq!(tool.used_bytes("bulk/media").expect("no error"), None);
    }
}

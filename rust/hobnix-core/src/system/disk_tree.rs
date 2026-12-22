//! `lsblk`, read only (ADR 0036 SA2, SA6): the tree of one disk with its partitions, as the JSON the safety check of `hs backup init` reads.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::path::Path;
use std::time::Duration;

/// A read has a time limit.
const TIME_LIMIT: Duration = Duration::from_secs(30);
/// One disk with many partitions: far below this.
const OUTPUT_LIMIT: usize = 1 << 20;

/// The tree of a disk.
pub trait DiskTree: fmt::Debug + Send + Sync {
    /// Read. The answer of `lsblk -J -o PATH,FSTYPE,LABEL,MOUNTPOINTS <device>`.
    ///
    /// # Errors
    /// `NotFound` without `lsblk`, `Exited` when it fails, `Unparsable` when the answer is cut, `TimedOut` when it does not answer.
    fn tree(&self, device: &Path) -> Result<Vec<u8>, SystemError>;
}

/// The [`DiskTree`] of this machine: the `lsblk` program.
#[derive(Debug)]
pub(crate) struct LsblkTool {
    lsblk: Option<Program>,
    search_path: OsString,
}

impl LsblkTool {
    pub(crate) fn new(config: &Config) -> LsblkTool {
        LsblkTool {
            lsblk: config.program("lsblk"),
            search_path: config.search_path().to_os_string(),
        }
    }
}

impl DiskTree for LsblkTool {
    fn tree(&self, device: &Path) -> Result<Vec<u8>, SystemError> {
        let device = device.to_string_lossy();
        let not_found = || {
            SystemError::new(
                SystemName::Disks,
                "list",
                "lsblk",
                SystemErrorKind::NotFound,
            )
        };
        let program = self.lsblk.as_ref().ok_or_else(not_found)?;
        let args = ["-J", "-o", "PATH,FSTYPE,LABEL,MOUNTPOINTS", device.as_ref()];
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
        let finished = process::run(&call, SystemName::Disks, "list", "lsblk")?;
        if finished.code != Some(0) {
            return Err(SystemError::new(
                SystemName::Disks,
                "list",
                "lsblk",
                SystemErrorKind::Exited(finished.code),
            ));
        }
        if finished.is_stdout_cut {
            return Err(SystemError::new(
                SystemName::Disks,
                "list",
                "lsblk",
                SystemErrorKind::Unparsable,
            ));
        }
        Ok(finished.stdout)
    }
}

//! The reads of the health check about who may open a share (ADR 0036 SA1): `testparm`, `net conf listshares` and `sharesec <share> --view`.
//! Nothing changes: the programs only print what Samba holds.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::Duration;

/// The share ACLs of Samba.
pub trait ShareAcls: fmt::Debug + Send + Sync {
    /// Read. Whether this process runs as root (`id -u` is 0).
    ///
    /// # Errors
    /// None today.
    fn is_root(&self) -> Result<bool, SystemError>;

    /// Read. What `testparm -s --parameter-name=security` prints; empty when it cannot run.
    ///
    /// # Errors
    /// None today.
    fn security(&self) -> Result<String, SystemError>;

    /// Read. What `net conf listshares` prints; empty when it cannot run or fails.
    ///
    /// # Errors
    /// None today.
    fn listed_shares(&self) -> Result<String, SystemError>;

    /// Read. What `sharesec <share> --view` prints; empty when it cannot run.
    ///
    /// # Errors
    /// None today.
    fn view(&self, share: &str) -> Result<String, SystemError>;
}

/// A hung Samba tool is stopped after this.
const TIME_LIMIT: Duration = Duration::from_mins(1);
const OUTPUT_LIMIT: usize = 4 << 20;

/// The [`ShareAcls`] of this machine.
#[derive(Debug)]
pub(crate) struct SambaTools {
    testparm: Option<Program>,
    net: Option<Program>,
    sharesec: Option<Program>,
    search_path: OsString,
}

impl SambaTools {
    pub(crate) fn new(config: &Config) -> SambaTools {
        SambaTools {
            testparm: config.program("testparm"),
            net: config.program("net"),
            sharesec: config.program("sharesec"),
            search_path: config.search_path().to_os_string(),
        }
    }

    /// What the program printed, whatever its exit code is; empty when there is no program or it cannot run.
    fn print(&self, program: Option<&Program>, args: &[&str]) -> String {
        let Some(program) = program else {
            return String::new();
        };
        let call = Call {
            program,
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
        process::run(&call, SystemName::Shares, "run", "share acl")
            .map(|finished| String::from_utf8_lossy(&finished.stdout).into_owned())
            .unwrap_or_default()
    }
}

impl ShareAcls for SambaTools {
    fn is_root(&self) -> Result<bool, SystemError> {
        Ok(fs::metadata("/proc/self").is_ok_and(|meta| meta.uid() == 0))
    }

    fn security(&self) -> Result<String, SystemError> {
        Ok(self.print(self.testparm.as_ref(), &["-s", "--parameter-name=security"]))
    }

    fn listed_shares(&self) -> Result<String, SystemError> {
        // `net conf listshares || true`: a failure prints nothing the check could use
        Ok(self.print(self.net.as_ref(), &["conf", "listshares"]))
    }

    fn view(&self, share: &str) -> Result<String, SystemError> {
        Ok(self.print(self.sharesec.as_ref(), &[share, "--view"]))
    }
}

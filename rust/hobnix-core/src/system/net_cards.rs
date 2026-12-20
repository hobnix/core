//! The network cards of the server, read only (ADR 0036 SA1): the folder `/sys/class/net` that `lib/nic.sh` reads, and the address `br0` has, as
//! `hs config set` of scripts/config-change.sh asks them.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// `ip` answers at once; a hung one is stopped after this.
const TIME_LIMIT: Duration = Duration::from_secs(10);
const OUTPUT_LIMIT: usize = 1 << 20;

/// The network cards.
pub trait NetCards: fmt::Debug + Send + Sync {
    /// Read. Whether there is an interface of that name (`nic_exists`). `name` is one file name, never a path.
    ///
    /// # Errors
    /// None today.
    fn exists(&self, name: &str) -> Result<bool, SystemError>;

    /// Read. Whether it is a physical card: it has a `device` entry (`nic_physical`).
    ///
    /// # Errors
    /// None today.
    fn is_physical(&self, name: &str) -> Result<bool, SystemError>;

    /// Read. Whether a cable is connected: `carrier` says `1` (`nic_link`).
    ///
    /// # Errors
    /// None today.
    fn has_cable(&self, name: &str) -> Result<bool, SystemError>;

    /// Read. The network the server has on `br0` as `a.b.c.d/n`, written as `ip -4 -o addr show br0` prints its address (or the text of
    /// `HS_HOST_NET`, which stands in for it); None when there is none or it cannot be told.
    ///
    /// # Errors
    /// None today.
    fn host_address(&self) -> Result<Option<String>, SystemError>;
}

/// The [`NetCards`] of this machine.
#[derive(Debug)]
pub(crate) struct NetCardFiles {
    folder: PathBuf,
    host_net: Option<String>,
    ip: Option<Program>,
    search_path: OsString,
}

impl NetCardFiles {
    pub(crate) fn new(config: &Config) -> NetCardFiles {
        NetCardFiles {
            folder: PathBuf::from(config.filled("HS_SYS_NET").unwrap_or("/sys/class/net")),
            // `[ -n "${HS_HOST_NET+x}" ]`: set, also when empty
            host_net: config.text("HS_HOST_NET").map(str::to_string),
            ip: config.program("ip"),
            search_path: config.search_path().to_os_string(),
        }
    }

    /// One path under the folder of the cards; a name with a `/` or a `..` is no card.
    fn entry(&self, name: &str, file: Option<&str>) -> Option<PathBuf> {
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            return None;
        }
        let path = self.folder.join(name);
        Some(file.map_or(path.clone(), |file| path.join(file)))
    }
}

impl NetCards for NetCardFiles {
    fn exists(&self, name: &str) -> Result<bool, SystemError> {
        Ok(self
            .entry(name, None)
            .is_some_and(|path| path.symlink_metadata().is_ok() || path.exists()))
    }

    fn is_physical(&self, name: &str) -> Result<bool, SystemError> {
        Ok(self
            .entry(name, Some("device"))
            .is_some_and(|path| path.symlink_metadata().is_ok() || path.exists()))
    }

    fn has_cable(&self, name: &str) -> Result<bool, SystemError> {
        Ok(self
            .entry(name, Some("carrier"))
            .and_then(|path| fs::read_to_string(path).ok())
            .is_some_and(|text| text.trim_end_matches('\n') == "1"))
    }

    fn host_address(&self) -> Result<Option<String>, SystemError> {
        if let Some(net) = &self.host_net {
            return Ok(Some(net.clone()).filter(|text| !text.is_empty()));
        }
        let Some(program) = self.ip.as_ref() else {
            return Ok(None);
        };
        let call = Call {
            program,
            args: &["-4", "-o", "addr", "show", "br0"],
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
        // `|| true` of the script: an `ip` that fails is no address
        let Ok(finished) = process::run(&call, SystemName::NetCards, "run", "ip") else {
            return Ok(None);
        };
        let text = String::from_utf8_lossy(&finished.stdout);
        Ok(text
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(3))
            .map(str::to_string))
    }
}

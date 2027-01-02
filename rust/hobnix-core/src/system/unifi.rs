//! The router of the `unifi` variant of the network capability: the address and the API key kept by `hs net setup`, and the three reads
//! that are made with them. The key is read here and goes to `curl` on its input, never into its arguments or environment (ADR 0001).

use super::config::Config;
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use super::{SystemError, SystemErrorKind, SystemName};
use crate::Secret;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// `curl` asks for 15 seconds; it gets a little more to be started and read.
const TIME_LIMIT: Duration = Duration::from_secs(20);
/// A router with thousands of clients stays below this; a longer answer is not read as one.
const OUTPUT_LIMIT: usize = 8 << 20;

/// What there is of the kept connection, without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnifiFile {
    /// The file is there.
    Present,
    /// A link that leads nowhere: the vault it is kept in may be closed.
    Dangling,
    /// Nothing is there.
    Absent,
}

/// The lists the router is asked for. There is no other: the key could do anything, this program only reads these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnifiList {
    /// The networks and their DHCP ranges (`rest/networkconf`).
    Networks,
    /// The known clients with their reservations (`rest/user`).
    Users,
    /// Who is online now (`stat/sta`).
    Stations,
}

impl UnifiList {
    /// The endpoint below the site.
    pub fn path(self) -> &'static str {
        match self {
            UnifiList::Networks => "rest/networkconf",
            UnifiList::Users => "rest/user",
            UnifiList::Stations => "stat/sta",
        }
    }
}

/// An answer of the router, or why there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnifiAnswer {
    /// The body of an answer with status 200.
    Body(String),
    /// The kept file cannot be read (this needs root), or it holds no address and key.
    NotSetUp,
    /// No answer at this address.
    Silent {
        /// The address that was asked.
        url: String,
    },
    /// Another status than 200, with the start of the body.
    Status {
        /// The status of the answer.
        code: String,
        /// The first 300 characters of its body.
        body: String,
    },
}

/// The router as the reads see it. Every method only reads.
pub trait Unifi: fmt::Debug + Send + Sync {
    /// Read. What is kept of the connection.
    fn file(&self) -> UnifiFile;

    /// Read. One list of the router.
    ///
    /// # Errors
    /// `NotFound` when `curl` is not there.
    fn list(&self, list: UnifiList) -> Result<UnifiAnswer, SystemError>;
}

/// The [`Unifi`] of this machine.
#[derive(Debug)]
pub(crate) struct UnifiRouter {
    file: PathBuf,
    curl: Option<Program>,
    search_path: OsString,
}

impl UnifiRouter {
    pub(crate) fn new(config: &Config) -> UnifiRouter {
        UnifiRouter {
            file: config.state_folder().join("unifi"),
            curl: config.program(config.filled("HS_CURL").unwrap_or("curl")),
            search_path: config.search_path().to_os_string(),
        }
    }

    /// Line 1 is the address, line 2 the key. Nothing else is taken for an address, so that it can never be read as an option.
    fn connection(&self) -> Option<(String, Secret)> {
        let text = fs::read_to_string(&self.file).ok()?;
        let mut lines = text.lines();
        let url = lines.next()?.to_string();
        let key = lines.next().unwrap_or_default();
        let is_web = url.starts_with("https://") || url.starts_with("http://");
        (is_web && !key.is_empty()).then(|| (url, header_config(key)))
    }
}

/// The `curl` configuration that sets the header of the key.
fn header_config(key: &str) -> Secret {
    let quoted = key.replace('\\', "\\\\").replace('"', "\\\"");
    Secret::new(format!("header = \"X-API-KEY: {quoted}\"\n"))
}

impl Unifi for UnifiRouter {
    fn file(&self) -> UnifiFile {
        if fs::metadata(&self.file).is_ok() {
            UnifiFile::Present
        } else if fs::symlink_metadata(&self.file).is_ok_and(|data| data.is_symlink()) {
            UnifiFile::Dangling
        } else {
            UnifiFile::Absent
        }
    }

    fn list(&self, list: UnifiList) -> Result<UnifiAnswer, SystemError> {
        let Some((url, header)) = self.connection() else {
            return Ok(UnifiAnswer::NotSetUp);
        };
        let Some(program) = self.curl.as_ref() else {
            let missing = SystemErrorKind::NotFound;
            return Err(SystemError::new(SystemName::Unifi, "list", "curl", missing));
        };
        let address = format!("{url}/proxy/network/api/s/default/{}", list.path());
        // -k: the router has a certificate of its own
        let args = [
            "-sS",
            "-k",
            "-m",
            "15",
            "-w",
            "\n%{http_code}",
            "-X",
            "GET",
            "-H",
            "Accept: application/json",
            "-H",
            "Content-Type: application/json",
            "-K",
            "-",
            "--",
            &address,
        ];
        let call = Call {
            program,
            args: &args,
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Secret(&header),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Unifi, "list", list.path());
        Ok(match finished {
            Ok(done) if done.code == Some(0) && !done.is_stdout_cut => {
                answer(&String::from_utf8_lossy(&done.stdout))
            }
            _ => UnifiAnswer::Silent { url },
        })
    }
}

/// The body and the status that `-w` puts behind it.
fn answer(text: &str) -> UnifiAnswer {
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", text));
    if code == "200" {
        UnifiAnswer::Body(body.to_string())
    } else {
        UnifiAnswer::Status {
            code: code.to_string(),
            body: body.chars().take(300).collect(),
        }
    }
}

//! What the certificate of the domain controller needs from this server (scripts/dc-cert.sh `state`): the CA file of the setup, `openssl`
//! to read its end date, the clock, and the settings that move the places in tests (`HS_DC_REALM`, `HS_DC_TLS`).

use super::SystemError;
use super::config::Config;
use super::error::SystemName;
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A read has a time limit; the shell it replaces had none.
const TIME_LIMIT: Duration = Duration::from_secs(20);
const OUTPUT_LIMIT: usize = 1 << 20;
/// The folder of the certificate inside the controller.
const DEFAULT_TLS: &str = "/var/lib/samba/private/tls";
/// The certificate of the CA of this setup, in the state folder.
const CA_FILE: &str = "dc-ca.pem";

/// The domain controller as this server sees it.
pub trait Dc: fmt::Debug + Send + Sync {
    /// Read. `HS_DC_REALM`, the domain name instead of the one of `machine.toml`, when it is set and not empty.
    fn realm_override(&self) -> Option<String>;

    /// Read. The folder of the certificate inside the controller: `HS_DC_TLS`, else Samba's.
    fn tls_folder(&self) -> String;

    /// Read. The end date of the CA of this setup as `openssl x509 -enddate` writes it (`Dec 20 12:00:00 2036 GMT`), empty when `openssl`
    /// cannot read it; None when this server has no CA (no file, or an empty one).
    ///
    /// # Errors
    /// `TimedOut` when `openssl` takes too long.
    fn ca_end_date(&self) -> Result<Option<String>, SystemError>;

    /// Read. Seconds since 1970 now.
    fn now_seconds(&self) -> i64;
}

/// The [`Dc`] of this machine.
#[derive(Debug)]
pub(crate) struct DcTool {
    ca: PathBuf,
    openssl: Option<Program>,
    search_path: OsString,
    realm: Option<String>,
    tls: String,
}

impl DcTool {
    pub(crate) fn new(config: &Config) -> DcTool {
        DcTool {
            ca: config.state_folder().join(CA_FILE),
            openssl: config.program("openssl"),
            search_path: config.search_path().to_os_string(),
            realm: config.filled("HS_DC_REALM").map(str::to_string),
            tls: config
                .filled("HS_DC_TLS")
                .unwrap_or(DEFAULT_TLS)
                .to_string(),
        }
    }
}

impl Dc for DcTool {
    fn realm_override(&self) -> Option<String> {
        self.realm.clone()
    }

    fn tls_folder(&self) -> String {
        self.tls.clone()
    }

    fn ca_end_date(&self) -> Result<Option<String>, SystemError> {
        if std::fs::metadata(&self.ca).map_or(true, |file| file.len() == 0) {
            return Ok(None);
        }
        let Some(program) = &self.openssl else {
            return Ok(Some(String::new()));
        };
        let path = self.ca.to_string_lossy().into_owned();
        let args = ["x509", "-in", path.as_str(), "-noout", "-enddate"];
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
        let finished = process::run(&call, SystemName::Dc, "read the end date of", "the CA")?;
        let text = String::from_utf8_lossy(&finished.stdout).into_owned();
        let dates: Vec<&str> = text
            .lines()
            .map(|line| line.strip_prefix("notAfter=").unwrap_or(line))
            .collect();
        Ok(Some(dates.join("\n")))
    }

    fn now_seconds(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
            })
    }
}

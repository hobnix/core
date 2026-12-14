//! What the web role knows at start (#1429 step 2), read once and passed down (docs/CODE-PRACTICES.md "Rust: async and daemon"). Nix
//! gives the environment; the runtime settings come in the start file that root writes before the unit starts (`hobnixd web-values`,
//! step 4), because the unit cannot read `/var/lib/hs` (ADR 0037 rule 12). The file never holds a secret.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::{self, Read};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

/// The legacy socket of `web-serve.py` when `HS_WEB_LEGACY_SOCKET` is not set (ADR 0037 rule 2).
const LEGACY_SOCKET: &str = "/run/hs-web-legacy/legacy.sock";

/// The daemon's web socket when `HS_WEB_DAEMON_SOCKET` is not set (ADR 0037 rule 8).
const DAEMON_SOCKET: &str = "/run/hobnixd/web.sock";

/// The start file when `HS_WEB_START_FILE` is not set.
const START_FILE: &str = "/run/hobnix-web/start.json";

/// The web port when `HS_WEB_PORT` is not set, as in web-serve.py.
const PORT: u16 = 8480;

/// The largest start file that is read (the same limit as a line of the daemon socket).
const START_FILE_LIMIT: u64 = 1 << 20;

/// The values of the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Config {
    /// The IPv4 address to listen on (`HS_WEB_BIND`, empty = every address, as web-serve.py).
    pub(crate) bind: Ipv4Addr,
    /// The web port (`HS_WEB_PORT`).
    pub(crate) port: u16,
    /// `tailscale serve` is in front (`HS_WEB_SECURE=1`, setting `webTailscale`).
    pub(crate) is_secure: bool,
    /// A local proxy names the client in `X-Forwarded-For` (`HS_WEB_TRUST_PROXY=1`).
    pub(crate) is_proxy_trusted: bool,
    /// The frontend files (`HS_WEB_ROOT`); served by Rust from step 6.
    pub(crate) root: Option<PathBuf>,
    /// The socket of `web-serve.py` (`HS_WEB_LEGACY_SOCKET`).
    pub(crate) legacy_socket: PathBuf,
    /// The socket of the daemon (`HS_WEB_DAEMON_SOCKET`); used from step 5.
    pub(crate) daemon_socket: PathBuf,
    /// The start file (`HS_WEB_START_FILE`).
    pub(crate) start_file: PathBuf,
}

/// A value of the environment that cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConfigError {
    /// The variable or the file.
    pub(crate) name: String,
    /// What is wrong with it.
    pub(crate) why: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.why)
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Reads the environment through `var` (`std::env::var` in the binary, a table in tests).
    ///
    /// # Errors
    /// When the port or the bind address is not a number or an IPv4 address.
    pub(crate) fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Config, ConfigError> {
        let text = |name: &str| var(name).unwrap_or_default();
        let path = |name: &str, default: &str| {
            PathBuf::from(
                var(name)
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| default.to_string()),
            )
        };
        let port = match var("HS_WEB_PORT").filter(|value| !value.is_empty()) {
            None => PORT,
            Some(value) => value
                .trim()
                .parse()
                .map_err(|error: std::num::ParseIntError| ConfigError {
                    name: "HS_WEB_PORT".to_string(),
                    why: format!("{value:?} is not a port: {error}"),
                })?,
        };
        let bind_text = text("HS_WEB_BIND");
        let bind = if bind_text.is_empty() {
            Ipv4Addr::UNSPECIFIED
        } else {
            bind_text
                .parse()
                .map_err(|error: std::net::AddrParseError| ConfigError {
                    name: "HS_WEB_BIND".to_string(),
                    why: format!("{bind_text:?} is not an IPv4 address: {error}"),
                })?
        };
        Ok(Config {
            bind,
            port,
            is_secure: text("HS_WEB_SECURE") == "1",
            is_proxy_trusted: text("HS_WEB_TRUST_PROXY") == "1",
            root: var("HS_WEB_ROOT")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
            legacy_socket: path("HS_WEB_LEGACY_SOCKET", LEGACY_SOCKET),
            daemon_socket: path("HS_WEB_DAEMON_SOCKET", DAEMON_SOCKET),
            start_file: path("HS_WEB_START_FILE", START_FILE),
        })
    }
}

/// The runtime settings of the start file, as `web-serve.py` reads them today (ADR 0037 rule 12 "Values at start").
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StartValues {
    /// The setting `hostName` as stored.
    pub(crate) host_name: String,
    /// The machine's name as root saw it (`gethostname`).
    pub(crate) machine_name: String,
    /// The setting `webAllowedHosts` as stored (a comma list, or `*`).
    pub(crate) allowed_hosts: String,
    /// `<site>.<realm>` of the gateway, or empty (`local_domain()` of web-serve.py).
    pub(crate) local_domain: String,
    /// The route groups that Rust serves (rule 4), checked by [`super::groups::parse`].
    pub(crate) rust_routes: Vec<String>,
}

/// How the start file was found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// The file was read.
    Read(StartValues),
    /// There is no file: the values are empty (the caller logs it).
    Missing,
}

impl Start {
    /// The values, empty when the file is missing.
    pub(crate) fn values(self) -> StartValues {
        match self {
            Start::Read(values) => values,
            Start::Missing => StartValues::default(),
        }
    }
}

/// Reads the start file.
///
/// # Errors
/// When the file cannot be read, is larger than 1 MiB, or is not the JSON of [`StartValues`].
pub(crate) fn read_start(path: &Path) -> Result<Start, ConfigError> {
    let failed = |why: String| ConfigError {
        name: path.display().to_string(),
        why,
    };
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Start::Missing),
        Err(error) => return Err(failed(error.to_string())),
    };
    let mut text = Vec::new();
    file.take(START_FILE_LIMIT + 1)
        .read_to_end(&mut text)
        .map_err(|error| failed(error.to_string()))?;
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > START_FILE_LIMIT {
        return Err(failed("larger than 1 MiB".to_string()));
    }
    serde_json::from_slice(&text)
        .map(Start::Read)
        .map_err(|error| failed(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn config(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let table: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        Config::from_vars(|name| table.get(name).cloned())
    }

    #[test]
    fn an_empty_environment_gives_the_defaults_of_web_serve() {
        let found = config(&[]).unwrap();
        assert_eq!(found.bind, Ipv4Addr::UNSPECIFIED);
        assert_eq!(found.port, 8480);
        assert!(!found.is_secure && !found.is_proxy_trusted);
        assert_eq!(found.root, None);
        assert_eq!(found.legacy_socket, Path::new(LEGACY_SOCKET));
        assert_eq!(found.daemon_socket, Path::new(DAEMON_SOCKET));
        assert_eq!(found.start_file, Path::new(START_FILE));
    }

    #[test]
    fn the_environment_is_read() {
        let found = config(&[
            ("HS_WEB_BIND", "127.0.0.1"),
            ("HS_WEB_PORT", "8080"),
            ("HS_WEB_SECURE", "1"),
            ("HS_WEB_TRUST_PROXY", "1"),
            ("HS_WEB_ROOT", "/srv/web"),
            ("HS_WEB_LEGACY_SOCKET", "/tmp/l.sock"),
        ])
        .unwrap();
        assert_eq!(found.bind, Ipv4Addr::LOCALHOST);
        assert_eq!(found.port, 8080);
        assert!(found.is_secure && found.is_proxy_trusted);
        assert_eq!(found.root, Some(PathBuf::from("/srv/web")));
        assert_eq!(found.legacy_socket, Path::new("/tmp/l.sock"));
    }

    #[test]
    fn a_bad_port_or_an_ipv6_bind_is_refused() {
        for (name, value) in [
            ("HS_WEB_PORT", "http"),
            ("HS_WEB_PORT", "70000"),
            ("HS_WEB_PORT", "-1"),
            ("HS_WEB_BIND", "::"),
            ("HS_WEB_BIND", "localhost"),
        ] {
            assert_eq!(config(&[(name, value)]).unwrap_err().name, name, "{value}");
        }
    }

    #[test]
    fn the_start_file_is_read_missing_is_empty_and_extra_fields_are_refused() {
        let dir = std::env::temp_dir().join(format!("hobnix-web-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("start.json");
        assert_eq!(read_start(&path).unwrap(), Start::Missing);
        assert_eq!(Start::Missing.values(), StartValues::default());
        std::fs::write(
            &path,
            r#"{"host_name":"homebox","machine_name":"nixos","allowed_hosts":"a.lan","local_domain":"main.home.lan","rust_routes":["skeleton"]}"#,
        )
        .unwrap();
        let values = read_start(&path).unwrap().values();
        assert_eq!(values.host_name, "homebox");
        assert_eq!(values.rust_routes, ["skeleton"]);
        std::fs::write(&path, r#"{"host_name":"x","token":"secret"}"#).unwrap();
        assert!(read_start(&path).is_err());
        std::fs::write(&path, vec![b' '; 1 << 21]).unwrap();
        assert_eq!(read_start(&path).unwrap_err().why, "larger than 1 MiB");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

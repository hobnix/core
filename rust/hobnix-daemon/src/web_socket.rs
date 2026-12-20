//! The web socket of the root daemon, `/run/hobnixd/web.sock` (ADR 0037 rule 2, hobnix/core#1429 step 5): hobnix-web, which runs
//! without root, asks it for what only root can read. Only the user of the web role may connect (its uid from `/etc/passwd`, checked
//! on every connection); a connection of anybody else is closed without a reply. One request per connection: both sides write their
//! [`Hello`](hobnix_core::api::socket::Hello), then hobnix-web writes one request and the daemon answers one line. In #1429 there are two
//! operations, neither needs a session: `page` (values of the sign-in page) and `facts` (the lines next to the sign-in form).
//!
//! The socket is opened only when the unit names it (`HS_WEB_DAEMON_SOCKET`, set by web-units.nix where the web interface is on).

pub mod auth;
pub mod board;
pub mod changes;
pub mod events;
mod facts;
pub mod files;
mod listen;
pub mod live;
mod page;
pub mod pair;
mod peer;
pub mod reads;
pub mod rest;
pub mod streams;
pub mod terminal;

pub use facts::Facts;
pub use listen::{Exchange, MAX_CONNECTIONS, run, serve};
pub use page::PagePlaces;
pub use peer::{WebUser, find_user};

use crate::journal::Journal;
use crate::supervisor::Supervisor;
use hobnix_core::system::{Config, Host};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Starts the web socket under `supervisor` when the unit names one; without it the daemon runs as before.
pub fn start(supervisor: &mut Supervisor, config: &Config, journal: Journal) {
    if let Some(settings) = Settings::from_env() {
        let host = Host::from_config(config);
        supervisor.spawn(
            "web-socket",
            run(settings, host, supervisor.shutdown_token(), journal),
        );
    }
}

/// The account of the web role (web-units.nix).
pub const WEB_USER: &str = "hobnix-web";

/// The account list the uid is read from.
const PASSWD_FILE: &str = "/etc/passwd";

/// The state folder when `HS_STATE_DIR` is not set.
const STATE_DIR: &str = "/var/lib/hs";

/// How long the facts are reused when `HS_WEB_FACTS_TTL` is not set (web-serve.py: 20 s).
const FACTS_TTL: Duration = Duration::from_secs(20);

/// Where the web socket is and what its answers are read from, from the environment of the unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The socket (`HS_WEB_DAEMON_SOCKET`).
    pub socket: PathBuf,
    /// The account list (`/etc/passwd`).
    pub passwd: PathBuf,
    /// The values of `page`.
    pub page: PagePlaces,
    /// The state database with the live document `status` (`HS_STATE_DB`, else `state.db` in `HS_STATE_DIR`).
    pub state_db: PathBuf,
    /// How long the facts are reused (`HS_WEB_FACTS_TTL` seconds).
    pub facts_ttl: Duration,
}

impl Settings {
    /// The settings from the environment through `var`, with the names and defaults of web-serve.py; None when no socket is named.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Option<Settings> {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let socket = PathBuf::from(set("HS_WEB_DAEMON_SOCKET")?);
        let state = PathBuf::from(set("HS_STATE_DIR").unwrap_or_else(|| STATE_DIR.to_string()));
        let facts_ttl = set("HS_WEB_FACTS_TTL")
            .and_then(|seconds| seconds.trim().parse::<u64>().ok())
            .map_or(FACTS_TTL, Duration::from_secs);
        Some(Settings {
            socket,
            passwd: PathBuf::from(PASSWD_FILE),
            page: PagePlaces::from_vars(&var, &state),
            state_db: set("HS_STATE_DB").map_or_else(|| state.join("state.db"), PathBuf::from),
            facts_ttl,
        })
    }

    /// The settings of this process's environment.
    pub fn from_env() -> Option<Settings> {
        Settings::from_vars(|name| std::env::var(name).ok())
    }

    /// The account list, for a test.
    #[must_use]
    pub fn with_passwd(mut self, passwd: &Path) -> Settings {
        self.passwd = passwd.to_path_buf();
        self
    }
}

#[cfg(test)]
mod tests;

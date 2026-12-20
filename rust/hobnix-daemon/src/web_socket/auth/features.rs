//! `features` of the session, login and setup answers (#1430 step 4c): `features()` of scripts/web-serve.py, field by field. It says what
//! the server switched on, never a token or an expiry. `tests/web_features_cases.py` records what Python answers for fixed files and
//! the tests of this module give the same.
//!
//! The package parts, `extensions` (the pages of the packages that are on), `slots` and the live topics of package reads, need the
//! package registry in Rust (#1431, as the role of a package entry in [`Signin::check`](super::Signin::check)). Until then they are
//! empty, so `signin` is not in the default `webRustRoutes` of a server with packages that declare a web page.

use super::Signin;
use crate::web_socket::page::{PagePlaces, first_run_wizard_open, read_text, runtime_setting};
use hobnix_core::api::allow::{CoreTopic, Topic, core_topics};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The state folder when `HS_STATE_DIR` is not set.
const STATE_DIR: &str = "/var/lib/hs";

/// The capability list of the system (Nix) when `HS_CAPABILITIES_FILE` is not set.
const CAPABILITIES_FILE: &str = "/etc/hs/capabilities";

/// Where the values of `features` come from.
#[derive(Debug, Clone)]
pub struct FeatureSettings {
    /// The state folder (`HS_STATE_DIR`): `capabilities-on`, `capabilities-off` and the overlay of the capability table.
    pub(super) state: PathBuf,
    /// The capabilities Nix switched on (`HS_CAPABILITIES_FILE`).
    pub(super) capabilities_file: PathBuf,
    /// The table of the core (`HS_CAPABILITIES_TSV`, else `lib/capabilities.tsv` in `HS_SCRIPTS`).
    pub(super) capabilities_tsv: Option<PathBuf>,
    /// The table of the installed packages (`HS_CAPABILITIES_TSV_OVERLAY`).
    pub(super) tsv_overlay: PathBuf,
    /// The names of the live-state topics (`lib/live-topics.tsv` in `HS_SCRIPTS`).
    pub(super) live_topics: Option<PathBuf>,
    /// The name of this node when it is fixed (a test); None = the kernel's name.
    pub(super) hostname: Option<String>,
    /// The buttons `vps update` / `vps watch` when there is no setting (`HS_WEB_VPS_HOST`).
    pub(super) vps_host: String,
    /// The VPS status document when there is no setting (`HS_WEB_PROXY_URL`); a capability while `hs config migrate-settings` is not run.
    pub(super) proxy_url: String,
    /// The core reads that have a live topic.
    pub(super) topics: Vec<CoreTopic>,
}

impl FeatureSettings {
    /// The places from the environment through `var`.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> FeatureSettings {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let state = PathBuf::from(set("HS_STATE_DIR").unwrap_or_else(|| STATE_DIR.to_owned()));
        let scripts = |file: &str| set("HS_SCRIPTS").map(|folder| Path::new(&folder).join(file));
        FeatureSettings {
            capabilities_file: PathBuf::from(
                set("HS_CAPABILITIES_FILE").unwrap_or_else(|| CAPABILITIES_FILE.to_owned()),
            ),
            capabilities_tsv: set("HS_CAPABILITIES_TSV")
                .map(PathBuf::from)
                .or_else(|| scripts("lib/capabilities.tsv")),
            tsv_overlay: set("HS_CAPABILITIES_TSV_OVERLAY")
                .map_or_else(|| state.join("generated/capabilities.tsv"), PathBuf::from),
            live_topics: scripts("lib/live-topics.tsv"),
            hostname: None,
            vps_host: var("HS_WEB_VPS_HOST").unwrap_or_default(),
            proxy_url: var("HS_WEB_PROXY_URL").unwrap_or_default(),
            // reads.jsonl is part of the program; a test reads every line
            topics: core_topics().unwrap_or_default(),
            state,
        }
    }

    /// The `features` object now.
    pub fn build(&self, page: &PagePlaces) -> Value {
        let setting = |key: &str| runtime_setting(&page.settings, key);
        let terminal = setting("webTerminal").map_or(page.terminal, |value| value == "true");
        let vps = setting("vpsHost").map_or(!self.vps_host.is_empty(), |value| !value.is_empty());
        json!({
            "setup_wizard": page.first_run.as_deref().is_some_and(first_run_wizard_open),
            "terminal": terminal,
            "vps": vps,
            "capabilities": self.capabilities(page),
            "extensions": [],
            "slots": [],
            "host": self.host(),
            "language": setting("language").unwrap_or_default(),
            "dashboard": setting("dashboard").unwrap_or_default(),
            "live": true,
            "topics": self.topic_map(),
        })
    }

    /// `socket.gethostname()`.
    fn host(&self) -> String {
        self.hostname
            .clone()
            .or_else(hobnix_core::system::host_name)
            .unwrap_or_default()
    }

    /// `capabilities()` of `scripts/hs_ext.py`, by the rules of scripts/lib/capability.sh: named in the file of the system, or implied by a
    /// runtime setting, minus what `hs ext disable` switched off; sorted.
    pub fn capabilities(&self, page: &PagePlaces) -> Vec<String> {
        let lines = |path: &Path| -> BTreeSet<String> {
            read_text(path)
                .map(|text| {
                    text.lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut on = lines(&self.capabilities_file);
        on.extend(lines(&self.state.join("capabilities-on")));
        let tables = [self.capabilities_tsv.as_deref(), Some(&*self.tsv_overlay)];
        for text in tables.into_iter().flatten().filter_map(read_text) {
            for line in text.split('\n') {
                if line.starts_with('#') || line.trim().is_empty() {
                    continue;
                }
                let columns: Vec<&str> = line.split('\t').collect();
                if let [name, implied_by, ..] = columns.as_slice()
                    && implied_by.split(',').any(|key| self.switched_on(page, key))
                {
                    on.insert((*name).to_owned());
                }
            }
        }
        for off in lines(&self.state.join("capabilities-off")) {
            on.remove(&off);
        }
        on.into_iter().collect()
    }

    /// Whether the runtime setting `key` is set to something other than empty, `false` or `0`; the environment Nix fills from an old
    /// machine.toml still counts for `vpsHost` and `proxyStatusUrl` while there is no setting.
    fn switched_on(&self, page: &PagePlaces, key: &str) -> bool {
        let value = runtime_setting(&page.settings, key).unwrap_or_else(|| match key {
            "vpsHost" => self.vps_host.clone(),
            "proxyStatusUrl" => self.proxy_url.clone(),
            _ => String::new(),
        });
        !matches!(value.as_str(), "" | "false" | "0")
    }

    /// The names of the live-state topics: column 1 of `live-topics.tsv`; unreadable = none.
    pub(crate) fn topic_names(&self) -> BTreeSet<String> {
        let Some(text) = self.live_topics.as_deref().and_then(read_text) else {
            return BTreeSet::new();
        };
        text.lines()
            .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
            .filter_map(
                |line| match line.split('\t').collect::<Vec<_>>().as_slice() {
                    [name, _, _, ..] => Some((*name).to_owned()),
                    _ => None,
                },
            )
            .collect()
    }

    /// `live_topic_map()`: the URL of each core read -> its live-state topic. A pool topic (kind, word) is
    /// `/api/sys/<words>?pool=<x>` for each pool that has a topic `<kind>-<word>-<x>`.
    fn topic_map(&self) -> Value {
        let names = self.topic_names();
        let mut out = Map::new();
        for read in &self.topics {
            let base = format!("/api/sys/{}", read.words.join("/"));
            match &read.topic {
                Topic::Name(topic) => {
                    out.insert(base, Value::String(topic.clone()));
                }
                Topic::Pool(kind, word) => {
                    let prefix = format!("{kind}-{word}-");
                    let pools = names.iter().filter_map(|name| {
                        let pool = name.strip_prefix(&prefix)?;
                        is_pool_name(pool).then_some((pool, name))
                    });
                    for (pool, name) in pools {
                        out.insert(format!("{base}?pool={pool}"), Value::String(name.clone()));
                    }
                }
            }
        }
        Value::Object(out)
    }
}

/// `POOL_NAME` of web-serve.py: lower case, a letter first, at most 12 characters.
fn is_pool_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && name.len() <= 12
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

impl Signin {
    /// The `features` of an answer that signs a person in or tells who is signed in.
    pub(super) fn features(&self) -> Value {
        self.settings.features.build(&self.page)
    }
}

#[cfg(test)]
mod tests;

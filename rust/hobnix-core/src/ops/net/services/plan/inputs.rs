//! What the proxy and the other sources report, as the text of their tab-separated lines (`read_info`, `read_routes` and the others of
//! scripts/services.py).

use std::collections::{BTreeMap, BTreeSet};

/// The texts the planner compares the service files with. An empty text is a source that reports nothing.
#[derive(Debug, Clone, Default)]
pub struct PlanTexts {
    /// `provider info`: `key value`.
    pub info: String,
    /// `provider list`: `host path target id`.
    pub routes: String,
    /// `container address`.
    pub addresses: String,
    /// `provider owned-list`: `host path`, the routes hs made or adopted.
    pub owned: String,
    /// `provider specs`: `host line`; None when the proxy renders no host files.
    pub specs: Option<String>,
    /// `hs sys dns list`: `name type value`, the records that beat the wildcard.
    pub explicit: String,
    /// The slot of the local names, not the public one.
    pub is_local: bool,
}

/// What the proxy is.
pub(super) struct Proxy {
    /// Its name as a sentence starts with it.
    pub(super) name: String,
    /// `name` as it is, for the middle of a line.
    pub(super) given_name: String,
    pub(super) domains: Vec<String>,
    pub(super) is_public: bool,
    features: BTreeSet<String>,
}

impl Proxy {
    pub(super) fn new(text: &str) -> Proxy {
        let values: BTreeMap<&str, &str> = text
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect();
        let words = |key: &str| {
            let value = values.get(key).copied().unwrap_or("");
            value.split(',').filter(|word| !word.is_empty())
        };
        let given = values.get("name").copied().filter(|name| !name.is_empty());
        let mut letters = given.unwrap_or("the proxy").chars();
        let first = letters
            .next()
            .map(|letter| letter.to_uppercase().to_string());
        Proxy {
            name: first.unwrap_or_default() + &letters.as_str().to_lowercase(),
            given_name: values.get("name").copied().unwrap_or("").to_string(),
            domains: words("domains").map(str::to_string).collect(),
            is_public: values.get("public").is_none_or(|public| *public == "yes"),
            features: words("features").map(str::to_string).collect(),
        }
    }

    /// A proxy that says nothing can route paths and nothing else.
    pub(super) fn renders(&self, feature: &str) -> bool {
        if self.features.is_empty() {
            feature == "paths"
        } else {
            self.features.contains(feature)
        }
    }
}

/// host, path.
pub(super) type Place = (String, String);

/// The fields of the lines that have at least `least` of them and a first one.
fn rows(text: &str, least: usize) -> impl Iterator<Item = Vec<&str>> {
    text.lines()
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .filter(move |fields| {
            fields.len() >= least && fields.first().is_some_and(|first| !first.is_empty())
        })
}

fn place(host: &str, path: &str) -> Place {
    let path = if path.is_empty() { "/" } else { path };
    (host.to_lowercase(), path.to_string())
}

/// `host:port` of a target, without scheme and path; the local slot keeps `https://`.
fn target(text: &str, keeps_https: bool) -> String {
    let text = text.trim();
    let is_https = keeps_https && text.starts_with("https://");
    let bare = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let bare = bare.split('/').next().unwrap_or("");
    let has_port = bare.rsplit_once(':').is_some_and(|(_, port)| {
        !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
    });
    let scheme = if is_https { "https://" } else { "" };
    let port = if has_port { "" } else { ":80" };
    format!("{scheme}{bare}{port}")
}

/// The routes the proxy has, in the order it lists them; a later line for a place replaces the target.
pub(super) fn routes(text: &str, keeps_https: bool) -> Vec<(Place, String)> {
    let mut routes: Vec<(Place, String)> = Vec::new();
    for fields in rows(text, 3) {
        if let [host, path, to, ..] = fields.as_slice() {
            let place = place(host, path);
            let to = target(to, keeps_https);
            match routes.iter_mut().find(|(known, _)| *known == place) {
                Some((_, old)) => *old = to,
                None => routes.push((place, to)),
            }
        }
    }
    routes
}

pub(super) fn owned(text: &str) -> BTreeSet<Place> {
    rows(text, 2)
        .filter_map(|fields| match fields.as_slice() {
            [host, path, ..] => Some(place(host, path)),
            _ => None,
        })
        .collect()
}

pub(super) fn addresses(text: &str) -> BTreeMap<String, String> {
    rows(text, 2)
        .filter_map(|fields| match fields.as_slice() {
            [name, address, ..] => Some(((*name).to_string(), (*address).to_string())),
            _ => None,
        })
        .collect()
}

/// host to the set of its spec lines.
pub(super) fn specs(text: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut specs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (host, line) in text.lines().filter_map(|line| line.split_once('\t')) {
        if !host.is_empty() && !line.is_empty() {
            specs
                .entry(host.to_lowercase())
                .or_default()
                .insert(line.to_string());
        }
    }
    specs
}

/// name to the value of its explicit DNS record.
pub(super) fn explicit(text: &str) -> BTreeMap<String, String> {
    rows(text, 3)
        .filter_map(|fields| match fields.as_slice() {
            [name, _, value, ..] if !name.starts_with('*') => {
                Some((name.to_lowercase(), (*value).to_string()))
            }
            _ => None,
        })
        .collect()
}

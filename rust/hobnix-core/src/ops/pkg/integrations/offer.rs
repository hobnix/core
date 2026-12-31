//! What one manifest offers. A manifest with any wrong block offers nothing (`manifest_problems` of `scripts/lib/pkg_integrations.py`).

use super::address::{Addresses, filled};
use crate::system::Host;
use toml::{Table, Value as Toml};

/// The keys of a block that have their own meaning; every other key is passed through in `extra`.
const ENVELOPE: [&str; 3] = ["api_url", "key_file", "key_header"];
const MAX_EXTRA: usize = 20;
const MAX_EXTRA_LENGTH: usize = 200;
const STATE_ROOT: &str = "/var/lib/hs";

/// Folders below `/var/lib/hs` that the core uses: no package offers a key from one of these names (`RESERVED` of the script;
/// tests/pkg-integrations-rust.sh compares the two lists).
const RESERVED: &[&str] = &[
    "adopting",
    "apps",
    "capabilities",
    "detached",
    "disks",
    "docs-site",
    "expiry",
    "ext",
    "generated",
    "golden",
    "iso",
    "jobs",
    "lock",
    "metrics",
    "nodes",
    "packages",
    "posters",
    "recovering",
    "removals",
    "removed",
    "reports",
    "runs",
    "settings",
    "src",
    "state",
    "unifi",
    "matrix-hook",
    "media-ntfy",
    "dhcp-ranges",
    "setup-choice",
    "blueprints",
];

/// A prefix covers a family (`RESERVED_PREFIXES` of the script).
const RESERVED_PREFIXES: &[&str] = &[
    "apps-",
    "backup",
    "remote",
    "node-key",
    "node-known",
    "docker",
    "recipe",
    "capabilities-",
    "disk",
    "vault",
    "notify",
    "luks",
    "ports",
    "dc-ca",
    "machine",
    "last-rebuild",
    "live-measure",
    "restic",
    "health",
    "heartbeat",
    "migrate",
    "pkg-",
    "services",
    "share-",
    "snapshots",
    "scrub",
    "selftest",
    "update-",
    "vps-",
    "wear-",
    "zoraxy",
    "grafana",
    "testlab",
    "ext-",
    "bulk-",
    "deck-",
    "event-",
    "first-run",
    "gateway",
    "homepage",
    "incident",
    "parity-",
    "pci-",
    "spindown",
    "sync-",
    "cf-",
    "api-tokens",
    "tailscale",
    "unifi-",
    "iso-",
    "src-",
    "state",
    "stat-",
    "hs-",
];

/// One row, in the order it is sorted by.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Offer {
    pub(super) package: String,
    pub(super) integration: String,
    pub(super) source: String,
    pub(super) api_url: String,
    pub(super) key_file: String,
    pub(super) extra: String,
    pub(super) key_header: String,
}

/// A first character of `first`, then up to `more` of `rest`.
fn is_word(text: &str, first: fn(char) -> bool, rest: fn(char) -> bool, more: usize) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(first) && chars.clone().count() <= more && chars.all(rest)
}

fn is_name(text: &str) -> bool {
    is_word(
        text,
        |letter| letter.is_ascii_lowercase(),
        |letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-',
        usize::MAX,
    )
}

fn is_authority_char(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || "._{}-".contains(letter)
}

/// Python's `\s`, which also counts the four separator controls.
fn is_space(letter: char) -> bool {
    letter.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&letter)
}

/// `http(s)://host[:port][/path]`, without spaces, with no other placeholders than `{host}` and `{port}`.
fn is_url(text: &str) -> bool {
    let Some(rest) = text
        .strip_prefix("http://")
        .or_else(|| text.strip_prefix("https://"))
    else {
        return false;
    };
    let (authority, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let is_port = |digits: &str| {
        digits == "{port}"
            || ((1..=5).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit()))
    };
    let bare = text.replace("{host}", "").replace("{port}", "");
    !host.is_empty()
        && host.chars().all(is_authority_char)
        && port.is_none_or(is_port)
        && !path.chars().any(is_space)
        && !bare.contains(['{', '}'])
}

fn is_reserved(name: &str) -> bool {
    RESERVED.contains(&name)
        || RESERVED_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// An absolute path below the folder of the offering package, or its own `stat-<name>` (`key_file_problem` without the disk).
fn is_key_file(path: &str, provider: &str) -> bool {
    if !is_name(provider) || is_reserved(provider) {
        return false;
    }
    if path
        .chars()
        .any(|letter| is_space(letter) || letter.is_ascii_control())
        || !path.starts_with('/')
    {
        return false;
    }
    if path.split('/').any(|part| part == "..") {
        return false;
    }
    let flat = path == [STATE_ROOT, "/stat-", provider].concat()
        && is_word(
            provider,
            |letter| letter.is_ascii_lowercase() || letter.is_ascii_digit(),
            |letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-',
            40,
        );
    let base = [STATE_ROOT, "/", provider, "/"].concat();
    flat || (path.starts_with(&base)
        && path.len() > base.len()
        && !path.ends_with('/')
        && !path.contains("//"))
}

fn is_header(text: &str) -> bool {
    is_word(
        text,
        |letter| letter.is_ascii_alphabetic(),
        |letter| letter.is_ascii_alphanumeric() || letter == '-',
        39,
    )
}

/// Plain text for `extra`: no comma, no control character, no line separator.
fn is_plain(text: &str) -> bool {
    text.chars().count() <= MAX_EXTRA_LENGTH
        && !text.chars().any(|letter| {
            letter.is_control() || letter == ',' || letter == '\u{2028}' || letter == '\u{2029}'
        })
}

fn is_extra_key(text: &str) -> bool {
    is_word(
        text,
        |letter| letter.is_ascii_lowercase(),
        |letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '_',
        39,
    )
}

/// A key that may be absent but must be right when it is there.
fn optional(block: &Table, key: &str, is_right: impl Fn(&str) -> bool) -> bool {
    block
        .get(key)
        .is_none_or(|value| value.as_str().is_some_and(is_right))
}

fn is_block(name: &str, value: &Toml, package: &str) -> bool {
    let Some(block) = value.as_table() else {
        return false;
    };
    let extra: Vec<(&String, &Toml)> = block
        .iter()
        .filter(|(key, _)| !ENVELOPE.contains(&key.as_str()))
        .collect();
    is_name(name)
        && optional(block, "api_url", is_url)
        && optional(block, "key_file", |path| is_key_file(path, package))
        && optional(block, "key_header", is_header)
        && extra.len() <= MAX_EXTRA
        && extra
            .iter()
            .all(|(key, passed)| is_extra_key(key) && passed.as_str().is_some_and(is_plain))
}

fn dashed(value: Option<&str>) -> String {
    value
        .filter(|text| !text.is_empty())
        .unwrap_or("-")
        .to_string()
}

/// The kind of the package; anything that is not one of the three is `-`.
fn source(manifest: &Table) -> String {
    let kind = manifest.get("kind").and_then(Toml::as_str);
    dashed(kind.filter(|kind| matches!(*kind, "recipe" | "extension" | "capability")))
}

/// The rows of one package, of the integration `only` when it is named.
pub(super) fn offers(
    host: &Host,
    addresses: &mut Addresses,
    package: &str,
    manifest: &Table,
    only: Option<&str>,
) -> Vec<Offer> {
    let Some(blocks) = manifest.get("integrations").and_then(Toml::as_table) else {
        return Vec::new();
    };
    if !blocks
        .iter()
        .all(|(name, value)| is_block(name, value, package))
    {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (name, value) in blocks {
        let (Some(block), true) = (value.as_table(), only.is_none_or(|only| only == name)) else {
            continue;
        };
        let text = |key: &str| block.get(key).and_then(Toml::as_str);
        let mut extra: Vec<String> = block
            .iter()
            .filter(|(key, _)| !ENVELOPE.contains(&key.as_str()))
            .filter_map(|(key, passed)| Some(format!("{key}={}", passed.as_str()?)))
            .collect();
        extra.sort_by(|left, right| left.split('=').next().cmp(&right.split('=').next()));
        let api_url = text("api_url").and_then(|url| filled(host, addresses, url, package));
        found.push(Offer {
            package: package.to_string(),
            integration: name.clone(),
            source: source(manifest),
            api_url: dashed(api_url.as_deref()),
            key_file: dashed(text("key_file")),
            extra: dashed(Some(&extra.join(","))),
            key_header: dashed(text("key_header")),
        });
    }
    found
}

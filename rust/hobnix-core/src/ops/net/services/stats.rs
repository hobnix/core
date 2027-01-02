//! `services stats`: the live values of the dashboard tiles as `service index label state value unit` (`stats_rows` of
//! scripts/services.sh, `stats-plan` and `stat-value` of services.py). The key of a service is read by the system layer only.

use super::descriptor::{Descriptor, all};
use super::live::{address_of, addresses};
use super::valid::Rules;
use crate::Result;
use crate::ops::net::{CALLERS, NetRows, row};
use crate::ops::{Declaration, Field, NoInput, Read, Role, Target};
use crate::secrets::VaultState;
use crate::system::{Host, KeyFile};

mod value;

/// The operation `services stats`.
pub(crate) struct Stats;

impl Read for Stats {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "services stats",
        summary: "The live values of the dashboard tiles: service, index, label, state, value and unit",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        let addresses = addresses(host);
        let rules = Rules::new();
        let mut lines = String::new();
        for (name, service) in all(host) {
            let Some(service) = service.filter(|service| rules.is_valid(&name, service)) else {
                continue;
            };
            let Some(address) = address_of(&service, &addresses).filter(|found| !found.is_empty())
            else {
                continue;
            };
            of_service(host, &name, &service, &address, &mut lines);
        }
        Ok(NetRows(lines))
    }
}

/// The lines of one service.
fn of_service(host: &Host, name: &str, service: &Descriptor, address: &str, lines: &mut String) {
    let scheme = service.text("scheme").unwrap_or_else(|| "http".into());
    let port = service.port_or_none();
    let usual = if scheme == "https" { "443" } else { "80" };
    let port = if port == usual {
        String::new()
    } else {
        format!(":{port}")
    };
    let listed = service.value("stats").and_then(toml::Value::as_array);
    for (index, stat) in listed.into_iter().flatten().enumerate() {
        let text = |key: &str| stat.get(key).and_then(toml::Value::as_str);
        let words = |key: &str| {
            let words: Vec<&str> = text(key).unwrap_or("").split_whitespace().collect();
            if words.is_empty() {
                "-".to_string()
            } else {
                words.join(" ")
            }
        };
        let url = format!("{scheme}://{address}{port}{}", text("path").unwrap_or(""));
        let secret = text("secret");
        let auth = text("auth").unwrap_or("-");
        let closed = || VaultState::from_usage(&host.scripts().vault_usage()) == VaultState::Closed;
        let blocked = secret.and_then(|secret| match host.proxy().key_file(secret) {
            KeyFile::Present => None,
            KeyFile::Dangling if closed() => Some("locked"),
            KeyFile::Dangling | KeyFile::Absent => Some("nokey"),
        });
        let found = blocked.is_none().then(|| {
            let key = secret.map(|secret| (secret, auth));
            let body = host.proxy().fetch(&url, key)?;
            value::of(&body, stat)
        });
        let found = found.flatten();
        let state = blocked.unwrap_or(if found.is_some() { "ok" } else { "failed" });
        row(
            lines,
            &[
                name,
                &index.to_string(),
                &words("label"),
                state,
                found.as_deref().unwrap_or("-"),
                &words("unit"),
            ],
        );
    }
}

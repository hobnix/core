//! `slot_off TAB <slot> TAB <name>` for every slot of the release whose `requires` is off on this server, so the install dialog can say that it
//! adds a card once `<name>` is on (`slot_lines` of `scripts/pkg_repo.py`, `requires_off` of `scripts/lib/pkg_slots.py`). Best effort, as there:
//! a package without slots, or one that cannot be read, adds no line.

use crate::Result;
use crate::ops::parts::capability_is_on;
use crate::ops::pkg::list::applied;
use crate::ops::pkg::verified::Verified;
use crate::system::{Host, Overlay};
use toml::{Table, Value as Toml};

/// The settings that the environment of hs-web still counts for, until `hs config migrate-settings` has moved them.
const OLD_SETTINGS: [(&str, &str); 2] = [
    ("vpsHost", "HS_WEB_VPS_HOST"),
    ("proxyStatusUrl", "HS_WEB_PROXY_URL"),
];

/// Whether a capability is on as the web interface counts it (`capabilities()` of `scripts/hs_ext.py`), or a recipe of that name was applied.
fn is_on(host: &Host, name: &str) -> Result<bool> {
    let record = applied(host.packages().installed()?.as_deref());
    if record.contains_key(name) || capability_is_on(name, host)? {
        return Ok(true);
    }
    let parts = host.parts();
    let switched_off = parts
        .overlay(Overlay::Off)?
        .is_some_and(|text| text.lines().any(|line| line.trim() == name));
    if switched_off {
        return Ok(false);
    }
    for row in parts.switches()?.iter().filter(|row| row.name == name) {
        for (setting, variable) in OLD_SETTINGS {
            if row.settings.iter().any(|key| key == setting)
                && parts.setting(setting)?.is_none()
                && parts
                    .web_variable(variable)?
                    .is_some_and(|value| !matches!(value.as_str(), "" | "false" | "0"))
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn entries<'table>(table: &'table Table, key: &str) -> impl Iterator<Item = &'table Table> {
    table
        .get(key)
        .and_then(Toml::as_array)
        .into_iter()
        .flatten()
        .filter_map(Toml::as_table)
}

/// Every slot of the document with what it requires, in the order of the script.
fn slots(document: &Table) -> Vec<(&'static str, &str)> {
    let mut found = Vec::new();
    if let Some(web) = document.get("web").and_then(Toml::as_table) {
        if let Some(page) = web.get("page").and_then(Toml::as_table) {
            push(&mut found, "page", page);
            for tab in entries(page, "tabs") {
                push(&mut found, "tab", tab);
            }
            if let Some(state) = page.get("state").and_then(Toml::as_table) {
                push(&mut found, "state card", state);
            }
        }
        for action in entries(web, "actions") {
            push(&mut found, "action", action);
        }
    }
    for check in entries(document, "health") {
        push(&mut found, "health check", check);
    }
    found
}

fn push<'table>(
    found: &mut Vec<(&'static str, &'table str)>,
    slot: &'static str,
    table: &'table Table,
) {
    if let Some(required) = table.get("requires").and_then(Toml::as_str) {
        found.push((slot, required));
    }
}

/// The `slot_off` lines. The slots are in `capability.toml` of an extension, else in `package.toml`.
pub(super) fn off(host: &Host, package: &Verified) -> Result<Vec<Vec<String>>> {
    let capability = package
        .file(host, "capability.toml", None)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse::<Table>().ok())
        .filter(|table| !table.is_empty());
    let document = capability.as_ref().unwrap_or(&package.manifest);
    let mut rows = Vec::new();
    for (slot, required) in slots(document) {
        if !is_on(host, required)? {
            rows.push(vec![
                "slot_off".to_string(),
                slot.to_string(),
                required.to_string(),
            ]);
        }
    }
    Ok(rows)
}

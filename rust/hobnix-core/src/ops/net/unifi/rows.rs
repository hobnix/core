//! The lines of the `unifi` reads, made from what the router lists as the `jq` and Python of the script make them.

use super::super::row;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// `.field` of jq for `//`: missing, null and false have no value.
fn given(entry: &Value, field: &str) -> Option<String> {
    match entry.get(field)? {
        Value::Null | Value::Bool(false) => None,
        Value::String(text) => Some(text.clone()),
        other @ (Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_)) => {
            Some(other.to_string())
        }
    }
}

/// `@tsv`: what would break the line or the field is written as an escape.
fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn is_reserved(entry: &Value) -> bool {
    entry.get("use_fixedip") == Some(&Value::Bool(true))
}

/// name, subnet, dhcp, first and last address of every network that has a subnet.
pub(super) fn networks(entries: &[Value]) -> String {
    let mut lines = String::new();
    for entry in entries {
        let Some(subnet) = given(entry, "ip_subnet").filter(|subnet| !subnet.is_empty()) else {
            continue;
        };
        let name = given(entry, "name").unwrap_or_default();
        let dhcp = given(entry, "dhcpd_enabled").unwrap_or_else(|| "false".to_string());
        let dash = || "-".to_string();
        let first = given(entry, "dhcpd_start").unwrap_or_else(dash);
        let last = given(entry, "dhcpd_stop").unwrap_or_else(dash);
        let fields = [name, subnet, dhcp, first, last].map(|field| escaped(&field));
        row(&mut lines, &fields.each_ref().map(String::as_str));
    }
    lines
}

#[derive(Default)]
struct Client {
    mac: String,
    name: String,
    is_reserved: bool,
    is_online: bool,
}

/// ip, mac, name and reserved|online|reserved+online of every address, by address.
pub(super) fn clients(users: &[Value], stations: &[Value]) -> String {
    let filled = |entry: &Value, field: &str| given(entry, field).filter(|text| !text.is_empty());
    let mut found: BTreeMap<(Vec<u32>, String), Client> = BTreeMap::new();
    let reserved = users.iter().filter(|entry| is_reserved(entry));
    let listed = reserved
        .map(|entry| (entry, "fixed_ip", true))
        .chain(stations.iter().map(|entry| (entry, "ip", false)));
    for (entry, field, is_reservation) in listed {
        let Some(address) = filled(entry, field) else {
            continue;
        };
        let parts = address.split('.');
        let order = parts.map(|part| part.parse().unwrap_or(0)).collect();
        let client = found.entry((order, address)).or_insert_with(|| Client {
            mac: given(entry, "mac").unwrap_or_default(),
            ..Client::default()
        });
        client.is_reserved |= is_reservation;
        client.is_online |= !is_reservation;
        if client.name.is_empty() {
            client.name = filled(entry, "name")
                .or_else(|| filled(entry, "hostname"))
                .unwrap_or_default();
        }
    }
    let mut lines = String::new();
    for ((_, address), client) in &found {
        let name = client.name.replace('\t', " ");
        let name = if name.is_empty() { "-" } else { &name };
        let how = match (client.is_reserved, client.is_online) {
            (true, true) => "reserved+online",
            (true, false) => "reserved",
            _ => "online",
        };
        row(&mut lines, &[address, &client.mac, name, how]);
    }
    lines
}

/// mac, name and how for everyone who has this address, each line once.
pub(super) fn users_of(ip: &str, users: &[Value], stations: &[Value]) -> BTreeSet<[String; 3]> {
    let has = |entry: &&Value, field: &str| entry.get(field).and_then(Value::as_str) == Some(ip);
    let line = |entry: &Value, how: &str| {
        let name = given(entry, "name")
            .or_else(|| given(entry, "hostname"))
            .unwrap_or_else(|| "?".to_string());
        let mac = given(entry, "mac").unwrap_or_default();
        [escaped(&mac), escaped(&name), how.to_string()]
    };
    let reserved = users
        .iter()
        .filter(|entry| is_reserved(entry) && has(entry, "fixed_ip"))
        .map(|entry| line(entry, "reserved"));
    let online = stations
        .iter()
        .filter(|entry| has(entry, "ip"))
        .map(|entry| line(entry, "online"));
    reserved.chain(online).collect()
}

/// The first address reserved for this MAC.
pub(super) fn reserved(mac: &str, users: &[Value]) -> Option<String> {
    let mac = mac.to_lowercase();
    users
        .iter()
        .filter(|entry| {
            let listed = given(entry, "mac").unwrap_or_default();
            is_reserved(entry) && listed.to_ascii_lowercase() == mac
        })
        .find_map(|entry| given(entry, "fixed_ip"))
}

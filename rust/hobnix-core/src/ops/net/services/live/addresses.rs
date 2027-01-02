//! The address of each running instance (`cmd_addrs` of scripts/services.py).

use crate::system::Host;
use serde_json::Value;

/// `container TAB address` lines: the first global IPv4 of a running instance, `eth0` or `enp5s0` first; no bridge of Docker.
pub(in crate::ops::net::services) fn addresses(host: &Host) -> String {
    // an Incus that does not answer is a server without instances
    let instances = host.incus().instance_records().unwrap_or_default();
    instances.iter().filter_map(line_of).collect()
}

fn line_of(instance: &Value) -> Option<String> {
    let status = instance.get("status")?.as_str()?;
    if !status.eq_ignore_ascii_case("running") {
        return None;
    }
    let name = instance.get("name")?.as_str()?;
    let cards = instance.get("state")?.get("network")?.as_object()?;
    let first = ["eth0", "enp5s0"];
    let others = cards
        .keys()
        .map(String::as_str)
        .filter(|card| !first.contains(card) && *card != "lo" && !card.starts_with("docker"));
    let address = first.into_iter().chain(others).find_map(|card| {
        let addresses = cards.get(card)?.get("addresses")?.as_array()?;
        addresses.iter().find_map(|address| {
            let text = |key: &str| address.get(key).and_then(Value::as_str);
            let is_wanted = text("family") == Some("inet") && text("scope") == Some("global");
            is_wanted.then(|| text("address")).flatten()
        })
    })?;
    Some(format!("{name}\t{address}\n"))
}

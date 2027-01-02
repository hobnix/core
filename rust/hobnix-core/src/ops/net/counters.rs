//! The rows of `netmap-counters.sh`: `id TAB rx TAB tx`, totals since the boot; what cannot be read is `-` in both.

use super::row;
use crate::system::Host;
use serde_json::Value;

/// wan, host, every bridge, every instance.
pub(super) fn lines(host: &Host) -> String {
    let reads = host.net_reads();
    let route = reads.counter_route();
    let interface = route
        .lines()
        .find_map(|line| {
            let mut words = line.split_whitespace();
            words.by_ref().find(|&word| word == "dev")?;
            words.next()
        })
        .unwrap_or("");
    let port = reads.physical_port(interface);
    let mut lines = String::new();
    interface_row(
        host,
        "wan",
        port.as_deref().unwrap_or(interface),
        &mut lines,
    );
    interface_row(host, "host", interface, &mut lines);
    for bridge in reads.bridges() {
        interface_row(host, &format!("bridge:{bridge}"), &bridge, &mut lines);
    }
    // an Incus that cannot be asked gives no instance rows
    for instance in reads.instance_states().unwrap_or_default() {
        instance_row(&instance, &mut lines);
    }
    lines
}

fn interface_row(host: &Host, id: &str, interface: &str, lines: &mut String) {
    let (received, sent) = totals(host, interface);
    row(lines, &[id, &received, &sent]);
}

/// The byte counters of an interface, `-` in both when they cannot be read.
pub(super) fn totals(host: &Host, interface: &str) -> (String, String) {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    host.net_reads()
        .byte_counters(interface)
        .filter(|(received, sent)| number(received) && number(sent))
        .unwrap_or_else(|| ("-".to_string(), "-".to_string()))
}

/// The sum over the cards of an instance, without `lo`; `-` while it has no network state.
pub(super) fn instance_totals(instance: &Value) -> (String, String) {
    let network = instance
        .get("state")
        .and_then(|state| state.get("network"))
        .and_then(Value::as_object);
    let Some(network) = network else {
        return ("-".to_string(), "-".to_string());
    };
    let total = |counter: &str| {
        network
            .iter()
            .filter(|(card, _)| card.as_str() != "lo")
            .filter_map(|(_, card)| card.get("counters")?.get(counter)?.as_u64())
            .fold(0u64, u64::saturating_add)
            .to_string()
    };
    (total("bytes_received"), total("bytes_sent"))
}

fn instance_row(instance: &Value, lines: &mut String) {
    let Some(name) = instance.get("name").and_then(Value::as_str) else {
        return;
    };
    let (received, sent) = instance_totals(instance);
    row(lines, &[&format!("instance:{name}"), &received, &sent]);
}

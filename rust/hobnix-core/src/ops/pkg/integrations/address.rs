//! `{port}` and `{host}` of an `api_url`, filled from the service record of the package; what cannot be filled is never guessed
//! (`_fill` and `instance_address` of `scripts/lib/pkg_integrations.py`).

use crate::system::Host;
use serde_json::{Map, Value};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use toml::{Table, Value as Toml};

/// Interfaces made inside the instance (the docker instance has many), never chosen.
const GUEST_ONLY: [&str; 3] = ["docker", "br-", "veth"];

/// The instances, asked once and only when a row needs `{host}`.
#[derive(Debug, Default)]
pub(super) struct Addresses(Option<Vec<Value>>);

impl Addresses {
    fn of(&mut self, host: &Host, name: &str) -> Option<String> {
        // an Incus that does not answer is no address
        let records = self
            .0
            .get_or_insert_with(|| host.incus().instance_records().unwrap_or_default());
        instance_address(records, name)
    }
}

/// An Incus instance name: no flag, no `remote:`, no path.
fn is_instance_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() <= 63
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
}

/// `{host}` is filled only where it is the whole host: in `http://{host}.example.org` an address would become part of a name.
fn is_whole_host(url: &str) -> bool {
    url.strip_prefix("http://{host}")
        .or_else(|| url.strip_prefix("https://{host}"))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
}

/// The URL with its placeholders filled, None when one of them cannot be.
pub(super) fn filled(
    host: &Host,
    addresses: &mut Addresses,
    url: &str,
    package: &str,
) -> Option<String> {
    if !url.contains("{port}") && !url.contains("{host}") {
        return Some(url.to_string());
    }
    let record: Table = host
        .packages()
        .service_record(package)
        .and_then(|text| text.parse().ok())
        .unwrap_or_default();
    let mut url = url.to_string();
    if url.contains("{port}") {
        let port = record
            .get("port")
            .and_then(Toml::as_integer)
            .filter(|port| (1..=65535).contains(port))?;
        url = url.replace("{port}", &port.to_string());
    }
    if url.contains("{host}") {
        let name = record
            .get("container")
            .and_then(Toml::as_str)
            .filter(|name| is_instance_name(name))?;
        if url.matches("{host}").count() != 1 || !is_whole_host(&url) {
            return None;
        }
        url = url.replace("{host}", &addresses.of(host, name)?);
    }
    Some(url)
}

fn object<'value>(value: &'value Value, key: &str) -> Option<&'value Map<String, Value>> {
    value.get(key).and_then(Value::as_object)
}

fn text<'value>(value: &'value Value, key: &str) -> Option<&'value str> {
    value.get(key).and_then(Value::as_str)
}

fn is_reserved_v6(address: Ipv6Addr) -> bool {
    // `is_reserved` of Python: everything outside global unicast (2000::/3), unique local (fc00::/7) and fec0::/10
    let [first, ..] = address.segments();
    !(first & 0xe000 == 0x2000 || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfec0)
}

fn is_reserved_v4(address: Ipv4Addr) -> bool {
    let [first, ..] = address.octets();
    first >= 240
}

/// An address another machine can have.
fn usable(text: &str) -> Option<IpAddr> {
    let address: IpAddr = text.parse().ok()?;
    let is_bad = address.is_loopback()
        || address.is_multicast()
        || address.is_unspecified()
        || match address {
            IpAddr::V4(v4) => v4.is_link_local() || is_reserved_v4(v4),
            IpAddr::V6(v6) => v6.is_unicast_link_local() || is_reserved_v6(v6),
        };
    (!is_bad).then_some(address)
}

/// The global addresses of each interface inside the instance that has the MAC address `mac`; interfaces without one are left out.
fn interfaces(instance: &Value, mac: &str) -> Vec<Vec<IpAddr>> {
    let network = instance
        .get("state")
        .and_then(|state| object(state, "network"));
    network
        .into_iter()
        .flatten()
        .filter(|(name, net)| {
            !GUEST_ONLY.iter().any(|prefix| name.starts_with(prefix))
                && text(net, "hwaddr").unwrap_or_default().to_lowercase() == mac
        })
        .map(|(_, net)| {
            net.get("addresses")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|address| text(address, "scope") == Some("global"))
                .filter_map(|address| usable(text(address, "address")?))
                .collect::<Vec<_>>()
        })
        .filter(|addresses| !addresses.is_empty())
        .collect()
}

/// The host part of a URL (IPv4, or `[IPv6]` without IPv4) of the running instance `name`: its only network card, with several `eth0`.
pub(super) fn instance_address(records: &[Value], name: &str) -> Option<String> {
    let mut named = records
        .iter()
        .filter(|record| text(record, "name") == Some(name));
    let (Some(instance), None) = (named.next(), named.next()) else {
        return None;
    };
    if !text(instance, "status")?.eq_ignore_ascii_case("running") {
        return None;
    }
    let cards: Vec<(&String, &Value)> = object(instance, "expanded_devices")?
        .iter()
        .filter(|(_, device)| text(device, "type") == Some("nic"))
        .collect();
    let (device, card) = match cards.as_slice() {
        [only] => *only,
        _ => cards
            .iter()
            .copied()
            .find(|(device, _)| *device == "eth0")?,
    };
    let config = object(instance, "expanded_config")
        .filter(|config| !config.is_empty())
        .or_else(|| object(instance, "config"));
    let volatile = format!("volatile.{device}.hwaddr");
    let mac = text(card, "hwaddr")
        .filter(|mac| !mac.is_empty())
        .or_else(|| config?.get(&volatile)?.as_str())?
        .to_lowercase();
    if mac.is_empty() {
        return None;
    }
    let have = interfaces(instance, &mac);
    let [addresses] = have.as_slice() else {
        return None;
    };
    let v4: Vec<&IpAddr> = addresses
        .iter()
        .filter(|address| address.is_ipv4())
        .collect();
    if v4.is_empty() {
        match addresses.as_slice() {
            [only] => Some(format!("[{only}]")),
            _ => None,
        }
    } else {
        match v4.as_slice() {
            [only] => Some(only.to_string()),
            _ => None,
        }
    }
}

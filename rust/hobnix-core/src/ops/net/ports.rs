//! `ports list` (`--list` of scripts/ports.sh): what listens on this server and in every running instance, and what the reverse proxy passes
//! on, each with its judgement. An admin interface behind the proxy is `WARN`; the front end turns that into exit 1. Read only.

use super::{CALLERS, NetRows, proxy, row};
use crate::Result;
use crate::locks::InstanceName;
use crate::ops::users::domain::controller_name;
use crate::ops::{Declaration, Field, NoInput, Read, Role, Target};
use crate::system::Host;
use serde_json::Value;
use std::collections::BTreeSet;

mod lists;

pub(super) use lists::Lists;

/// The operation `ports list`.
pub(crate) struct PortsList;

impl Read for PortsList {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "ports list",
        summary: "Open ports of the server and the running instances, and what the proxy passes on",
        role: Role::Admin,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        let lists = Lists::of(host, &controller_name(host)?);
        let instances = instances(host);
        let mut lines = listeners(host, &lists, &instances);
        lines.push_str(&proxy::lines(host, &lists, &instances));
        Ok(NetRows(lines))
    }
}

/// One instance and one of its addresses (`-` when it has none).
pub(super) struct Address {
    pub(super) name: String,
    pub(super) running: bool,
    pub(super) ip: String,
}

/// Every instance with each of its IPv4 addresses, in the order of `incus list`.
fn instances(host: &Host) -> Vec<Address> {
    let mut rows = Vec::new();
    for record in host.incus().instance_records().unwrap_or_default() {
        let Some(name) = record.get("name").and_then(Value::as_str) else {
            continue;
        };
        let running = record
            .get("status")
            .and_then(Value::as_str)
            .is_some_and(|status| status.eq_ignore_ascii_case("running"));
        let mut addresses = addresses_of(&record);
        if addresses.is_empty() {
            addresses.push("-".to_string());
        }
        rows.extend(addresses.into_iter().map(|address| Address {
            name: name.to_string(),
            running,
            ip: address,
        }));
    }
    rows
}

/// The global IPv4 addresses of an instance, as column 4 of `incus list` shows them.
fn addresses_of(record: &Value) -> Vec<String> {
    let network = record
        .get("state")
        .and_then(|state| state.get("network"))
        .and_then(Value::as_object);
    network
        .into_iter()
        .flatten()
        .filter(|(card, _)| card.as_str() != "lo")
        .filter_map(|(_, card)| card.get("addresses")?.as_array())
        .flatten()
        .filter(|address| {
            address.get("family").and_then(Value::as_str) == Some("inet")
                && address.get("scope").and_then(Value::as_str) != Some("link")
        })
        .filter_map(|address| address.get("address")?.as_str().map(str::to_string))
        .collect()
}

/// A socket of `ss` that is not bound to the loopback only.
struct Socket {
    protocol: &'static str,
    port: u32,
    bind: String,
    program: String,
}

/// The `listen` rows of the server and of every running instance.
fn listeners(host: &Host, lists: &Lists, instances: &[Address]) -> String {
    let mut names = vec!["host"];
    for row in instances.iter().filter(|row| row.running) {
        if !names.contains(&row.name.as_str()) {
            names.push(&row.name);
        }
    }
    let mut lines = String::new();
    for place in names {
        let output = if place == "host" {
            Some(host.net_reads().host_sockets())
        } else {
            InstanceName::try_from(place.to_string())
                .ok()
                .and_then(|name| host.incus().exec(&name, &["ss", "-H", "-tulnp"]).ok())
        };
        let Some(output) = output else {
            let reason = "ss not available inside";
            row(
                &mut lines,
                &["listen", place, "-", "-", "-", "-", "no-ss", reason],
            );
            continue;
        };
        for socket in sockets(&output) {
            let (status, note) = judge(lists, place, &socket);
            let port = socket.port.to_string();
            let (bind, program) = (&socket.bind, &socket.program);
            row(
                &mut lines,
                &[
                    "listen",
                    place,
                    socket.protocol,
                    &port,
                    bind,
                    program,
                    status,
                    &note,
                ],
            );
        }
    }
    lines
}

/// expected | admin | unexpected, and the note.
fn judge(lists: &Lists, place: &str, socket: &Socket) -> (&'static str, String) {
    let port = socket.port.to_string();
    if let Some((label, _)) = lists.admin(place, &port) {
        ("admin", label)
    } else if lists.is_expected(place, &port) {
        ("expected", "-".to_string())
    } else if socket.protocol == "udp" && socket.port >= 32_768 {
        // random high UDP ports: QUIC, mDNS answers, resolver sockets
        ("expected", "ephemeral".to_string())
    } else {
        ("unexpected", "-".to_string())
    }
}

/// `parse_ss` and the sort by port: one entry per protocol and port, loopback left out.
fn sockets(output: &str) -> Vec<Socket> {
    let mut seen = BTreeSet::new();
    let mut found: Vec<Socket> = output
        .lines()
        .filter_map(socket)
        .filter(|socket| seen.insert((socket.protocol, socket.port)))
        .collect();
    found.sort_by_key(|socket| (socket.port, socket.protocol));
    found
}

fn socket(line: &str) -> Option<Socket> {
    let mut words = line.split_whitespace();
    let first = words.next()?;
    let protocol = ["tcp", "udp"]
        .into_iter()
        .find(|protocol| first.starts_with(protocol))?;
    let local = words.nth(3)?;
    let (bind, port) = local.rsplit_once(':').unwrap_or((local, local));
    let port = port.parse().ok()?;
    let bind: String = bind
        .chars()
        .filter(|letter| !matches!(letter, '[' | ']'))
        .collect();
    let bind = bind.split('%').next().unwrap_or("");
    if bind.starts_with("127.") || bind == "::1" {
        return None;
    }
    let bind = match bind {
        "*" | "0.0.0.0" | "::" | "" => "all",
        other => other,
    };
    let program = line
        .split_once("((\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(name, _)| name)
        .filter(|name| !name.is_empty())
        .unwrap_or("-");
    Some(Socket {
        protocol,
        port,
        bind: bind.to_string(),
        program: program.to_string(),
    })
}

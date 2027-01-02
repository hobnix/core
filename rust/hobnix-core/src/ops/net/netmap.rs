//! `netmap` and `netmap topology` (scripts/netmap.sh): one row per node of the network map, `id TAB kind TAB parent TAB label TAB state
//! TAB rx TAB tx`. The ids and totals are those of `netmap counters`.

use super::services::descriptor::all;
use super::services::listed;
use super::{CALLERS, NetRows, counters, row};
use crate::Result;
use crate::ops::{Declaration, Field, NoInput, Read, Role, Target};
use crate::system::Host;
use serde_json::Value;
use std::collections::BTreeSet;

/// The operation `netmap`.
pub(crate) struct Netmap;

impl Read for Netmap {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "netmap",
        summary: "The network map: the way out, the server, bridges, instances and services",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        Ok(NetRows(Map::new(host, true).lines()))
    }
}

/// The operation `netmap topology`.
pub(crate) struct Topology;

impl Read for Topology {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "netmap topology",
        summary: "The network map without counters",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        Ok(NetRows(Map::new(host, false).lines()))
    }
}

struct Map<'a> {
    host: &'a Host,
    is_counted: bool,
    lines: String,
}

/// A text field: no tab or newline inside, `-` when empty.
fn clean(text: &str) -> String {
    let text = text.replace(['\t', '\n'], " ");
    if text.is_empty() {
        "-".to_string()
    } else {
        text
    }
}

impl<'a> Map<'a> {
    fn new(host: &'a Host, is_counted: bool) -> Map<'a> {
        Map {
            host,
            is_counted,
            lines: String::new(),
        }
    }

    fn node(
        &mut self,
        id: &str,
        kind: &str,
        parent: &str,
        label: &str,
        state: &str,
        totals: (&str, &str),
    ) {
        let (received, sent) = if self.is_counted { totals } else { ("-", "-") };
        let [id, parent, label, state] = [id, parent, label, state].map(clean);
        row(
            &mut self.lines,
            &[&id, kind, &parent, &label, &state, received, sent],
        );
    }

    /// A node that is an interface of this server: its state and counters are read.
    fn interface(&mut self, id: &str, kind: &str, parent: &str, label: &str, interface: &str) {
        let reads = self.host.net_reads();
        let state = reads.oper_state(interface).unwrap_or_default();
        let (received, sent) = counters::totals(self.host, interface);
        self.node(id, kind, parent, label, &state, (&received, &sent));
    }

    fn lines(mut self) -> String {
        let reads = self.host.net_reads();
        let route = reads.counter_route();
        let route = route.lines().next().unwrap_or("");
        let after = |key: &str| {
            let mut words = route.split_whitespace();
            words.by_ref().find(|&word| word == key)?;
            words.next()
        };
        let default = after("dev").unwrap_or("");
        let physical = reads.physical_port(default);
        let port = physical.as_deref().unwrap_or(default);
        let label = if port.is_empty() { "wan" } else { port };
        self.interface("wan", "wan", "-", label, port);
        let mut above = "wan";
        if let Some(gateway) = after("via") {
            self.node("gateway", "gateway", "wan", gateway, "", ("-", "-"));
            above = "gateway";
        }
        let name = reads.server_name();
        self.interface("host", "host", above, &name, default);
        let bridges = reads.bridges();
        for bridge in &bridges {
            self.interface(
                &format!("bridge:{bridge}"),
                "bridge",
                "host",
                bridge,
                bridge,
            );
        }
        let default_bridge = bridges.iter().find(|bridge| *bridge == default);
        let instances = self.instances(&bridges, default_bridge);
        self.services(&instances);
        self.lines
    }

    /// The instance rows, and the names they had.
    fn instances(&mut self, bridges: &[String], default: Option<&String>) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        // an Incus that cannot be asked gives no instance rows
        for instance in self.host.net_reads().instance_states().unwrap_or_default() {
            let text = |key: &str| instance.get(key).and_then(Value::as_str).unwrap_or("");
            let name = text("name");
            if name.is_empty() {
                continue;
            }
            let network = card_network(&instance);
            let bridge = network
                .filter(|network| bridges.iter().any(|bridge| bridge == network))
                .or_else(|| default.map(String::as_str));
            let parent =
                bridge.map_or_else(|| "host".to_string(), |bridge| format!("bridge:{bridge}"));
            let (received, sent) = counters::instance_totals(&instance);
            let state = text("status").to_ascii_lowercase();
            let id = format!("instance:{name}");
            self.node(&id, "instance", &parent, name, &state, (&received, &sent));
            names.insert(name.to_string());
        }
        names
    }

    fn services(&mut self, instances: &BTreeSet<String>) {
        for (name, service) in all(self.host) {
            let [name, title, target, ..] = listed(&name, service.as_ref());
            let place = target
                .rsplit_once(':')
                .map_or(target.as_str(), |(place, _)| place);
            let parent = if instances.contains(place) {
                format!("instance:{place}")
            } else {
                "host".to_string()
            };
            let label = if title.is_empty() { &name } else { &title };
            let id = format!("service:{name}");
            self.node(&id, "service", &parent, label, "-", ("-", "-"));
        }
    }
}

/// The network of the first network card of an instance's devices.
fn card_network(instance: &Value) -> Option<&str> {
    instance
        .get("expanded_devices")?
        .as_object()?
        .values()
        .filter(|device| device.get("type").and_then(Value::as_str) == Some("nic"))
        .find_map(|device| {
            let network = device.get("network").filter(|value| !value.is_null());
            network.or_else(|| device.get("parent"))?.as_str()
        })
}

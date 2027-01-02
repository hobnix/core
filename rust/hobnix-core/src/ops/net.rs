//! The reads of the network and its services: `net nics`, `net check`, `netmap`, `dns list`, `ports list`, `unifi`, `gateway` and the plain
//! ones of `services`. The lines are those of the scripts of those names (tests/*-rust.sh). Nothing changes.

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Operation, Read, Role, SysLines, Target};
use crate::system::Host;

mod check;
mod counters;
mod dns;
mod gateway;
mod netmap;
mod ports;
mod proxy;
mod services;
mod unifi;

pub use services::{PlanTexts, plan_lines};

#[cfg(test)]
mod tests;

/// The rows of one read, each ended by a newline.
pub(crate) struct NetRows(String);

impl SysLines for NetRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The operations of this module.
pub(super) fn operations() -> Vec<Operation> {
    vec![
        Operation::read::<dns::DnsList>(),
        Operation::read::<ports::PortsList>(),
        Operation::read::<NetCheck>(),
        Operation::read::<NetNics>(),
        Operation::read::<NetmapCounters>(),
        Operation::read::<gateway::Certs>(),
        Operation::read::<gateway::Health>(),
        Operation::read::<gateway::Routes>(),
        Operation::read::<gateway::Status>(),
        Operation::read::<netmap::Netmap>(),
        Operation::read::<netmap::Topology>(),
        Operation::read::<services::Apps>(),
        Operation::read::<services::List>(),
        Operation::read::<services::Plan>(),
        Operation::read::<services::Stats>(),
        Operation::read::<services::Tiles>(),
        Operation::read::<services::Show>(),
        Operation::read::<unifi::Clients>(),
        Operation::read::<unifi::Networks>(),
        Operation::read::<unifi::Reserved>(),
        Operation::read::<unifi::Used>(),
    ]
}

const CALLERS: &[Caller] = &[Caller::Cli, Caller::Web, Caller::Timer];

/// The operation `net nics`.
pub(crate) struct NetNics;

impl Read for NetNics {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "net nics",
        summary: "The physical network cards: name, link, MAC and which is in use",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        nic_lines(host).map(NetRows)
    }
}

/// One card per line, the one of `machine.toml` first, the others by name.
fn nic_lines(host: &Host) -> Result<String> {
    let current = host
        .machine()
        .current_text()?
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| table.get("nic")?.as_str().map(str::to_string));
    let reads = host.net_reads();
    let mut cards = reads.cards();
    cards.sort_by_key(|card| Some(card) != current.as_ref());
    let mut lines = String::new();
    for card in &cards {
        let link = if host.net_cards().has_cable(card)? {
            "up"
        } else {
            "down"
        };
        let mac = reads.mac(card).filter(|mac| !mac.is_empty());
        let is_current = if Some(card) == current.as_ref() {
            "yes"
        } else {
            "no"
        };
        row(
            &mut lines,
            &[card, link, mac.as_deref().unwrap_or("-"), is_current],
        );
    }
    Ok(lines)
}

/// One tab separated line.
fn row(lines: &mut String, fields: &[&str]) {
    lines.push_str(&fields.join("\t"));
    lines.push('\n');
}

/// The operation `net check`. A row that is `fail` is still an answer; the front end turns it into exit 1.
pub(crate) struct NetCheck;

impl Read for NetCheck {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "net check",
        summary: "Link, wireless, address, route, DNS and clock, each ok, warn or fail",
        role: Role::Admin,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        check::lines(host).map(NetRows)
    }
}

/// The operation `netmap counters`.
pub(crate) struct NetmapCounters;

impl Read for NetmapCounters {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "netmap counters",
        summary: "Byte counters of the nodes of the network map, one sample",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        Ok(NetRows(counters::lines(host)))
    }
}

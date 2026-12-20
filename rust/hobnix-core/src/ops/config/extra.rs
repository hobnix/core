//! What `check_extra` of scripts/config-change.sh does per option: refusals that need the server (a network card that is not there) and the
//! warnings, dangers and notes of the plan. The sentences are the script's, word for word.

use super::ipv4::Network;
use super::machine_lines;
use super::refusal::{ConfigRefusal, refuse};
use crate::Result;
use crate::ops::parts::capability_is_on;
use crate::system::Host;
use regex::Regex;
use serde::{Deserialize, Serialize};

/// One line of a plan that is not a step: `warn`, `danger`, `confirm_name` or `note`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ExtraLine {
    /// The word that starts the line.
    pub(crate) kind: String,
    /// The text after it.
    pub(crate) text: String,
}

fn line(kind: &str, text: impl Into<String>) -> ExtraLine {
    ExtraLine {
        kind: kind.to_string(),
        text: text.into(),
    }
}

fn invalid(text: impl Into<String>) -> crate::Error {
    refuse(ConfigRefusal::ValueInvalid, text)
}

/// The lines for `key` set to `value` (empty = off), or the refusal.
pub(super) fn extra(key: &str, value: &str, host: &Host) -> Result<Vec<ExtraLine>> {
    match key {
        "nic" => nic(value, host),
        "smbAllow" => smb_allow(value, host),
        "dhcpRange" if !value.is_empty() => Ok(vec![line(
            "note",
            "This only tells hs ct list which addresses your router hands out; set the same range on the router. Nothing on the network changes.",
        )]),
        "siteName" => site_name(value, host),
        "incusUi" if value == "false" => Ok(vec![line(
            "warn",
            "Port 8443 closes: the Incus web UI and incus remote clients stop working. An address set earlier stays until incus config unset core.https_address.",
        )]),
        "webTerminal" if value == "true" => Ok(vec![line(
            "warn",
            format!(
                "Everyone who can sign in to the web interface gets a shell as {} on this server.",
                host.machine().admin_user()?
            ),
        )]),
        "timeZone" => time_zone(value, host),
        "shareSnapshots" if value == "false" => Ok(vec![line(
            "note",
            "Switching snapshots off only stops the timer. Old snapshots stay on the disk but are no longer pruned.",
        )]),
        _ => Ok(Vec::new()),
    }
}

fn nic(value: &str, host: &Host) -> Result<Vec<ExtraLine>> {
    if value.is_empty() {
        return Err(refuse(
            ConfigRefusal::CannotSwitchOff,
            "nic cannot be switched off.",
        ));
    }
    let is_name = Regex::new("^[A-Za-z0-9_.-]{1,15}$").is_ok_and(|name| name.is_match(value));
    if !is_name {
        return Err(invalid("'nic' must be a network card name such as enp3s0."));
    }
    let cards = host.net_cards();
    if !cards.exists(value)? {
        return Err(invalid(format!(
            "There is no network card called {value} on this server (see ip link)."
        )));
    }
    if !cards.is_physical(value)? {
        return Err(invalid(format!(
            "{value} is not a physical network card (a bridge, VLAN or tunnel)."
        )));
    }
    let mut lines = vec![
        line(
            "danger",
            format!(
                "The server takes its network from {value} after hs rebuild. If the cable is not in that port, the server is offline: no SSH, no web, no Tailscale. The way back is a keyboard and screen at the server: hold the space bar while it starts and pick the previous generation."
            ),
        ),
        line("confirm_name", value),
    ];
    if !cards.has_cable(value)? {
        lines.push(line(
            "warn",
            format!("No cable is connected to {value} right now."),
        ));
    }
    Ok(lines)
}

fn smb_allow(value: &str, host: &Host) -> Result<Vec<ExtraLine>> {
    if value.is_empty() {
        return Err(refuse(
            ConfigRefusal::CannotSwitchOff,
            "smbAllow cannot be switched off.",
        ));
    }
    let mut networks = Vec::new();
    for word in value.split_whitespace() {
        let Ok(network) = Network::parse(word, true) else {
            return Err(invalid(format!(
                "'{word}' is not an IPv4 address or network such as 10.10.10.0/24 (no host bits after the slash)."
            )));
        };
        networks.push(network);
    }
    let mut lines = Vec::new();
    // the network of the server itself: a text that is no network is no warning
    let own = host
        .net_cards()
        .host_address()?
        .and_then(|text| Network::parse(&text, false).ok());
    if let Some(own) = own
        && !networks.iter().any(|listed| own.is_inside(*listed))
    {
        lines.push(line(
            "warn",
            format!(
                "The server's own network {} is not in the list: PCs there can no longer open the shares.",
                own.cidr()
            ),
        ));
    }
    lines.push(line(
        "note",
        "Only the Samba shares are affected; SSH and the web interface stay reachable.",
    ));
    Ok(lines)
}

fn site_name(value: &str, host: &Host) -> Result<Vec<ExtraLine>> {
    if value.is_empty() || !capability_is_on("gateway", host)? {
        return Ok(Vec::new());
    }
    let machine = host.machine();
    let from_file = machine
        .current_text()?
        .and_then(|text| machine_lines(&text, "siteName"))
        .unwrap_or_default();
    let old = if from_file.is_empty() {
        machine.site_name_text()?.unwrap_or_default()
    } else {
        from_file
    };
    let old = if old.is_empty() { "<old>" } else { &old };
    Ok(vec![line(
        "warn",
        format!(
            "The local names change from <svc>.{old}.<domain> to <svc>.{value}.<domain>. Create the DNS record *.{value} in the domain first; until then the new names do not resolve."
        ),
    )])
}

fn time_zone(value: &str, host: &Host) -> Result<Vec<ExtraLine>> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    if value.starts_with('/') || value.contains("..") {
        return Err(invalid(format!(
            "'{value}' is not a time zone such as Europe/Vienna."
        )));
    }
    if !host.machine().time_zone_exists(value)? {
        return Err(invalid(format!(
            "There is no time zone called {value} (see timedatectl list-timezones)."
        )));
    }
    Ok(Vec::new())
}

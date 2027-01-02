//! The reads of the `unifi` variant of the network capability (`networks`, `clients`, `used`, `reserved` of scripts/unifi.sh). Changing a
//! reservation, the setup and the check stay in the script.

use super::{CALLERS, NetRows, row};
use crate::ops::{Declaration, Field, FieldKind, NoInput, Read, Role, Target};
use crate::secrets::VaultState;
use crate::system::{Host, UnifiAnswer, UnifiFile, UnifiList};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod rows;

/// The operation `unifi networks`.
pub(crate) struct Networks;

impl Read for Networks {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "unifi networks",
        summary: "The networks of the router: name, subnet, DHCP and its range",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        let answer = entries(host, UnifiList::Networks)?;
        Ok(NetRows(rows::networks(&answer)))
    }
}

/// The operation `unifi clients`.
pub(crate) struct Clients;

impl Read for Clients {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "unifi clients",
        summary: "Every address that is reserved at the router or online",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        let users = entries(host, UnifiList::Users)?;
        let stations = entries(host, UnifiList::Stations)?;
        Ok(NetRows(rows::clients(&users, &stations)))
    }
}

/// The input of `unifi used`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UsedInput {
    /// The IPv4 address asked about.
    #[serde(default)]
    pub(crate) ip: String,
}

/// The operation `unifi used`.
pub(crate) struct Used;

impl Read for Used {
    type Input = UsedInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "unifi used",
        summary: "Who has this address: a reservation or a device that is online",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "ip",
        kind: FieldKind::Text,
        help: "An IPv4 address",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &UsedInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &UsedInput, host: &Host) -> Result<NetRows> {
        if !is_dotted(&input.ip) {
            return Err(Error::refused(format!(
                "'{}' is not an IPv4 address.",
                input.ip
            )));
        }
        let users = entries(host, UnifiList::Users)?;
        let stations = entries(host, UnifiList::Stations)?;
        let mut lines = String::new();
        for fields in rows::users_of(&input.ip, &users, &stations) {
            let [mac, name, how] = &fields;
            row(&mut lines, &[mac, name, how]);
        }
        Ok(NetRows(lines))
    }
}

/// The input of `unifi reserved`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReservedInput {
    /// The MAC address asked about.
    #[serde(default)]
    pub(crate) mac: String,
}

/// The operation `unifi reserved`.
pub(crate) struct Reserved;

impl Read for Reserved {
    type Input = ReservedInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "unifi reserved",
        summary: "The address reserved at the router for this MAC address",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "mac",
        kind: FieldKind::Text,
        help: "A MAC address",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &ReservedInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &ReservedInput, host: &Host) -> Result<NetRows> {
        let users = entries(host, UnifiList::Users)?;
        let mut lines = String::new();
        if let Some(address) = rows::reserved(&input.mac, &users) {
            row(&mut lines, &[&address]);
        }
        Ok(NetRows(lines))
    }
}

/// `^([0-9]{1,3}\.){3}[0-9]{1,3}$`.
fn is_dotted(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|part| {
            (1..=3).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// The `data` of one list of the router.
fn entries(host: &Host, list: UnifiList) -> Result<Vec<Value>> {
    let not_set_up = || {
        Error::missing(
            "UniFi is not set up on this server (or you are not root). Run: hs net setup",
        )
    };
    match host.unifi().file() {
        UnifiFile::Present => {}
        UnifiFile::Dangling
            if VaultState::from_usage(&host.scripts().vault_usage()) == VaultState::Closed =>
        {
            return Err(Error::refused("The vault is closed. Run: hs unlock"));
        }
        UnifiFile::Dangling | UnifiFile::Absent => return Err(not_set_up()),
    }
    match host.unifi().list(list)? {
        UnifiAnswer::Body(body) => data(&body),
        UnifiAnswer::NotSetUp => Err(not_set_up()),
        UnifiAnswer::Silent { url } => Err(Error::failed(format!(
            "The UniFi router does not answer at {url}."
        ))),
        UnifiAnswer::Status { code, body } => Err(refused_by_router(&code, list, &body)),
    }
}

fn refused_by_router(code: &str, list: UnifiList, body: &str) -> Error {
    let hint = if code == "401" || code == "403" {
        " The API key is wrong, or may not do this. Create a new one and run: hs net setup"
    } else {
        ""
    };
    Error::failed(format!(
        "UniFi answered {code} for GET {}: {body}{hint}",
        list.path()
    ))
}

fn data(body: &str) -> Result<Vec<Value>> {
    let answer: Value = serde_json::from_str(body)
        .map_err(|error| Error::failed("The answer of UniFi cannot be read.").because(error))?;
    match answer.get("data") {
        Some(Value::Array(entries)) => Ok(entries.clone()),
        _ => Err(Error::failed("The answer of UniFi cannot be read.")),
    }
}

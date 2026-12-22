//! The domain back end: the instance that is the domain controller (`dc_name` of scripts/lib/dc.sh) and the two searches of its
//! directory (`ldbsearch` inside it, a fixed command).

use super::ldif::{Want, lines};
use crate::locks::InstanceName;
use crate::system::Host;
use crate::{Error, Result};

/// The directory of the domain controller.
pub(super) const DATABASE: &str = "/var/lib/samba/private/sam.ldb";
const PEOPLE_FILTER: &str = "(&(objectCategory=person)(objectClass=user))";
const PEOPLE_ATTRIBUTES: [&str; 4] = [
    "sAMAccountName",
    "displayName",
    "userAccountControl",
    "primaryGroupID",
];
const GROUP_FILTER: &str = "(objectClass=group)";
const GROUP_ATTRIBUTES: [&str; 2] = ["sAMAccountName", "member"];

/// The instance that is the domain controller: `HS_DC`, else `dcName` of machine.toml, else the instance `dc1`, else `dc2`, else the first
/// one called `dc<number>`, else `dc1`.
pub(crate) fn controller_name(host: &Host) -> Result<String> {
    if let Some(name) = host.accounts().domain_controller_override() {
        return Ok(name);
    }
    if let Some(text) = host.machine().current_text()? {
        let configured = text.parse::<toml::Table>().ok().and_then(|table| {
            table
                .get("dcName")
                .and_then(|value| value.as_str().map(str::to_string))
        });
        if let Some(name) = configured.filter(|name| !name.is_empty()) {
            return Ok(name);
        }
    }
    // an Incus that does not answer is a server without instances, as the shell takes it
    let mut names: Vec<String> = host
        .incus()
        .instances()
        .unwrap_or_default()
        .into_iter()
        .map(|instance| instance.name)
        .filter(|name| {
            name.strip_prefix("dc")
                .is_some_and(|rest| rest.chars().all(|digit| digit.is_ascii_digit()))
        })
        .collect();
    names.sort();
    for wanted in ["dc1", "dc2"] {
        if names.iter().any(|name| name == wanted) {
            return Ok(wanted.to_string());
        }
    }
    Ok(names
        .into_iter()
        .next()
        .unwrap_or_else(|| "dc1".to_string()))
}

/// The instance of the domain controller, when it is there and running.
pub(super) fn running_controller(host: &Host) -> Result<InstanceName> {
    let name = controller_name(host)?;
    let found = host
        .incus()
        .instances()
        .unwrap_or_default()
        .into_iter()
        .find(|instance| instance.name == name);
    let Some(controller) = found else {
        return Err(Error::refused(format!(
            "No domain controller: this server has no instance '{name}' (guide: Benutzer und Freigaben)."
        )));
    };
    if controller.status.as_deref() != Some("Running") {
        return Err(Error::refused(format!(
            "The domain controller '{name}' is not running.\nFix: hs ct {name} start"
        )));
    }
    InstanceName::try_from(name)
}

/// The lines of the users or the groups of the directory, before they are sorted.
///
/// # Errors
/// `Refused` without a running domain controller; `Failed` when the search of the groups fails (the shell prints what it found and then
/// ends with a failure; here nothing is printed).
pub(super) fn directory(host: &Host, want: Want) -> Result<Vec<String>> {
    let controller = running_controller(host)?;
    let incus = host.incus();
    let search = |filter: &str, attributes: &[&str]| {
        let mut command = vec!["ldbsearch", "-H", DATABASE, filter];
        command.extend_from_slice(attributes);
        incus.exec(&controller, &command)
    };
    // the first search may fail without ending the command, as in the shell; the second one decides
    let people = search(PEOPLE_FILTER, &PEOPLE_ATTRIBUTES).unwrap_or_default();
    let groups = search(GROUP_FILTER, &GROUP_ATTRIBUTES)?;
    Ok(lines(&people, &groups, want))
}

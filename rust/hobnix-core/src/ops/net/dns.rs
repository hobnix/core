//! `dns list`: the names below `<siteName>.<domain>` in the DNS of the domain controller (`raw` of scripts/dns.sh), as
//! `name TAB type TAB value`. Asked with `samba-tool` as the controller's own machine account; no password.

use super::{CALLERS, NetRows, row};
use crate::locks::InstanceName;
use crate::ops::users::domain::controller_name;
use crate::ops::{Declaration, Field, NoInput, Read, Role, Target};
use crate::system::Host;
use crate::{Error, Result};

/// The operation `dns list`.
pub(crate) struct DnsList;

impl Read for DnsList {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "dns list",
        summary: "The names below the site name in the DNS of the domain",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        lines(host).map(NetRows)
    }
}

fn lines(host: &Host) -> Result<String> {
    let realm = realm(host)?.ok_or_else(|| {
        Error::refused(
            "There is no domain (adDomain) in machine.toml, so there is no DNS to put names into.",
        )
    })?;
    let site = site_name(host)?;
    // a controller that cannot be asked has no names, as the script takes it
    let Ok(controller) = InstanceName::try_from(controller_name(host)?) else {
        return Ok(String::new());
    };
    let command = [
        "samba-tool",
        "dns",
        "query",
        "127.0.0.1",
        &realm,
        &site,
        "ALL",
        "-P",
    ];
    let answer = host.incus().exec(&controller, &command).unwrap_or_default();
    let mut records = records(&answer, &site);
    records.sort();
    let mut lines = String::new();
    for record in records {
        let mut fields = record.split('\t');
        let name = format!("{}.{realm}", fields.next().unwrap_or(""));
        let (kind, value) = (fields.next().unwrap_or(""), fields.next().unwrap_or(""));
        row(&mut lines, &[&name, kind, value]);
    }
    Ok(lines)
}

/// `adDomain.realm` of machine.toml in lower case.
fn realm(host: &Host) -> Result<Option<String>> {
    Ok(host
        .machine()
        .current_text()?
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| {
            let realm = table.get("adDomain")?.get("realm")?.as_str()?;
            Some(realm.to_ascii_lowercase())
        })
        .filter(|realm| !realm.is_empty()))
}

/// The site name, checked to be one label of a DNS name.
fn site_name(host: &Host) -> Result<String> {
    let site: String = host
        .machine()
        .site_name_text()?
        .unwrap_or_default()
        .chars()
        .filter(|character| !matches!(character, ' ' | '\r' | '\n'))
        .map(|character| character.to_ascii_lowercase())
        .collect();
    let letter_or_digit = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let valid = site.len() <= 32
        && site.bytes().next().is_some_and(letter_or_digit)
        && site.bytes().last().is_some_and(letter_or_digit)
        && site
            .bytes()
            .all(|byte| letter_or_digit(byte) || byte == b'-');
    if !valid {
        return Err(Error::refused(format!(
            "siteName '{site}' is not a name for DNS (letters, digits, hyphen). Set siteName in machine.toml."
        )));
    }
    Ok(site)
}

/// The A and CNAME records of `samba-tool dns query`, as `name TAB type TAB value`.
fn records(answer: &str, site: &str) -> Vec<String> {
    let mut node = String::new();
    let mut records = Vec::new();
    for line in answer.lines() {
        if let Some(rest) = line.strip_prefix("  Name=") {
            let name = rest.split(',').next().unwrap_or("");
            node = if name.is_empty() {
                site.to_string()
            } else {
                format!("{name}.{site}")
            };
        } else if line.starts_with("    A: ") || line.starts_with("    CNAME: ") {
            let mut words = line.split_whitespace();
            let kind = words.next().unwrap_or("").trim_end_matches(':');
            let value = words.next().unwrap_or("");
            let value = value.strip_suffix('.').unwrap_or(value);
            records.push(format!("{node}\t{kind}\t{value}"));
        }
    }
    records
}

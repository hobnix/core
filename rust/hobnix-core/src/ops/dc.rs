//! The operations on the domain controller: `dc state`, the read of `hs sys dc state` (scripts/dc-cert.sh `state`): the CA of this setup
//! and the certificate the controller uses, as `key<TAB>value` lines.

use super::users::controller_name;
use crate::locks::InstanceName;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use regex::Regex;

mod date;
#[cfg(test)]
mod tests;

/// The operation `dc state`.
pub(crate) struct DcState;

/// The lines of the answer.
pub(crate) struct DcLines(Vec<String>);

impl SysLines for DcLines {
    fn sys_lines(&self) -> String {
        let mut text = String::new();
        for line in &self.0 {
            text.push_str(line);
            text.push('\n');
        }
        text
    }
}

impl Read for DcState {
    type Input = NoInput;
    type Output = DcLines;

    const DECLARATION: Declaration = Declaration {
        name: "dc state",
        summary: "The CA of this setup and the certificate of the domain controller",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    /// None: a certificate is no resource a lock or a signal knows.
    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<DcLines> {
        realm(host)?;
        let mut lines = Vec::new();
        match host.dc().ca_end_date()? {
            Some(until) => {
                lines.push("ca\tyes".to_string());
                lines.push(format!("ca_until\t{until}"));
            }
            None => lines.push("ca\tno".to_string()),
        }
        let name = controller_name(host)?;
        lines.push(format!("dc\t{name}"));
        lines.extend(certificate_lines(host, &name));
        Ok(DcLines(lines))
    }
}

/// `get_realm`: the domain name in lower case, `HS_DC_REALM` or the realm of `adDomain` in machine.toml.
fn realm(host: &Host) -> Result<String> {
    let mut found = host.dc().realm_override().unwrap_or_default();
    if found.is_empty() {
        let text = host.machine().current_text()?.unwrap_or_default();
        found = text
            .parse::<toml::Table>()
            .ok()
            .and_then(|table| {
                table
                    .get("adDomain")?
                    .get("realm")?
                    .as_str()
                    .map(str::to_string)
            })
            .unwrap_or_default();
    }
    let lower = found.to_ascii_lowercase();
    if lower.is_empty() {
        return Err(Error::refused(
            "This server has no domain (adDomain in machine.toml).\nFix: hs recipe domain",
        ));
    }
    Ok(lower)
}

/// The lines about the certificate of the controller: `cert none` when there is no such instance, `cert unreadable` when it cannot be read.
fn certificate_lines(host: &Host, name: &str) -> Vec<String> {
    let exists = host
        .incus()
        .instances()
        .unwrap_or_default()
        .iter()
        .any(|instance| instance.name == name);
    let controller = InstanceName::try_from(name.to_string())
        .ok()
        .filter(|_| exists);
    let Some(controller) = controller else {
        return vec!["cert\tnone".to_string()];
    };
    let tls = host.dc().tls_folder();
    let script = format!(
        "openssl x509 -in '{tls}/cert.pem' -noout -subject -enddate -ext subjectAltName; openssl verify -CAfile '{tls}/ca.pem' '{tls}/cert.pem'"
    );
    let Ok(output) = host.incus().exec(&controller, &["sh", "-c", &script]) else {
        return vec!["cert\tunreadable".to_string()];
    };
    let after = |prefix: &str| -> Vec<&str> {
        output
            .lines()
            .filter_map(|line| line.strip_prefix(prefix))
            .collect()
    };
    let names = Regex::new(r"DNS:[^, ]*").map_or_else(
        |_| Vec::new(),
        |pattern| {
            output
                .lines()
                .flat_map(|line| {
                    pattern
                        .find_iter(line)
                        .map(|found| found.as_str().trim_start_matches("DNS:"))
                })
                .collect::<Vec<&str>>()
        },
    );
    let end = after("notAfter=").join("\n");
    let mut lines = vec![
        "cert\tok".to_string(),
        format!("subject\t{}", after("subject=").join("\n")),
        format!("names\t{}", names.join(" ")),
        format!("valid_until\t{end}"),
    ];
    if let Some(expires) = date::seconds_of(&end) {
        lines.push(format!(
            "days_left\t{}",
            (expires - host.dc().now_seconds()) / 86_400
        ));
    }
    let is_checked = output.lines().any(|line| line.ends_with(": OK"));
    lines.push(format!(
        "checked\t{}",
        if is_checked { "yes" } else { "no" }
    ));
    lines
}

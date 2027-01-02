//! The facts about this server that more than one gateway read needs.

use super::files::RouteFiles;
use crate::Result;
use crate::system::Host;
use toml::{Table, Value};

pub(super) struct Server<'a> {
    pub(super) host: &'a Host,
    pub(super) files: RouteFiles,
    /// `<siteName>.<realm>`, when both are set.
    pub(super) domain: Option<String>,
    machine: Table,
}

/// `local_domain` of scripts/lib/localdomain.sh: `<siteName>.<realm>`, when both are set.
pub(in crate::ops::net) fn local_domain(host: &Host) -> Result<Option<String>> {
    let machine: Table = host
        .machine()
        .current_text()?
        .and_then(|text| text.parse().ok())
        .unwrap_or_default();
    let clean = |text: &str| -> String {
        let kept = text
            .chars()
            .filter(|letter| !matches!(letter, ' ' | '\r' | '\n'));
        kept.map(|letter| letter.to_ascii_lowercase()).collect()
    };
    let realm = machine
        .get("adDomain")
        .and_then(|domain| domain.get("realm"))
        .and_then(Value::as_str)
        .map(clean)
        .filter(|realm| !realm.is_empty());
    let site = clean(&host.machine().site_name_text()?.unwrap_or_default());
    Ok(realm
        .filter(|_| is_label(&site))
        .map(|realm| format!("{site}.{realm}")))
}

impl<'a> Server<'a> {
    pub(super) fn new(host: &'a Host) -> Result<Server<'a>> {
        let machine: Table = host
            .machine()
            .current_text()?
            .and_then(|text| text.parse().ok())
            .unwrap_or_default();
        let domain = local_domain(host)?;
        Ok(Server {
            host,
            files: RouteFiles::new(host.gateway().route_files()),
            domain,
            machine,
        })
    }

    /// `<key>=<port>` of `gateway-public`; `0` when there is none.
    pub(super) fn public_port(&self, key: &str) -> String {
        self.public_value(key).unwrap_or_else(|| "0".to_string())
    }

    fn public_value(&self, key: &str) -> Option<String> {
        let text = self.host.gateway().public_file();
        let start = format!("{key}=");
        let value = text.lines().find_map(|line| line.strip_prefix(&start));
        value.filter(|value| !value.is_empty()).map(str::to_string)
    }

    /// `off`, `staging` or `production`.
    pub(super) fn acme_mode(&self) -> &'static str {
        match self.public_value("acme").as_deref() {
            Some("staging") => "staging",
            Some("production") => "production",
            _ => "off",
        }
    }

    /// `off`, `tunnel`, `direct` or `tunnel,direct`.
    pub(super) fn public_proxy(&self, tunnel: &str) -> String {
        if self.host.gateway().reverse_proxy().as_deref() != Some("traefik-public") {
            return "off".to_string();
        }
        let modes: Vec<&str> = [
            (tunnel != "0").then_some("tunnel"),
            (self.acme_mode() != "off").then_some("direct"),
        ]
        .into_iter()
        .flatten()
        .collect();
        if modes.is_empty() {
            "off".to_string()
        } else {
            modes.join(",")
        }
    }

    pub(super) fn unit_state(&self) -> String {
        let said = self.host.gateway().unit_state();
        match said.trim_end_matches('\n') {
            state @ ("active" | "inactive" | "failed") => state.to_string(),
            _ => "unknown".to_string(),
        }
    }

    /// `free`, or the name of the program that listens (`unknown` when it has none).
    pub(super) fn port_owner(&self, port: &str) -> String {
        let line = self.host.gateway().listener(port);
        if line.is_empty() {
            return "free".to_string();
        }
        let name = line
            .split_once("users:((\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(name, _)| name)
            .filter(|name| !name.is_empty());
        name.unwrap_or("unknown").to_string()
    }

    /// `ok`, `wrong`, `missing` or `-`: does any name below the domain point at this server.
    pub(super) fn wildcard(&self) -> &'static str {
        let Some(domain) = &self.domain else {
            return "-";
        };
        let gateway = self.host.gateway();
        let own = gateway.host_ip();
        // a label nobody has a record for
        let name = format!("hs-check-{:08x}.{domain}", gateway.now());
        let answer = gateway.resolve(&name);
        let address = answer
            .lines()
            .find_map(|line| line.split_whitespace().next());
        match address {
            None => "missing",
            Some(address) if !own.is_empty() && address == own => "ok",
            Some(_) => "wrong",
        }
    }

    /// `webPort` of machine.toml, else 8480.
    pub(super) fn web_port(&self) -> String {
        match self.machine.get("webPort") {
            Some(Value::Integer(port)) => port.to_string(),
            Some(Value::String(port)) if !port.is_empty() => port.clone(),
            _ => "8480".to_string(),
        }
    }

    pub(super) fn has_web_ui(&self) -> bool {
        self.machine.get("webUi") == Some(&Value::Boolean(true))
    }

    pub(super) fn webui_url(&self) -> String {
        self.domain
            .as_ref()
            .map_or_else(|| "-".to_string(), |domain| format!("http://{domain}/"))
    }

    pub(super) fn direct_url(&self) -> String {
        let address = self.host.gateway().host_ip();
        if address.is_empty() {
            "-".to_string()
        } else {
            format!("http://{address}:{}/", self.web_port())
        }
    }
}

/// `^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$`.
fn is_label(site: &str) -> bool {
    let letter = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    site.len() <= 32
        && site.bytes().next().is_some_and(letter)
        && site.bytes().last().is_some_and(letter)
        && site.bytes().all(|byte| letter(byte) || byte == b'-')
}

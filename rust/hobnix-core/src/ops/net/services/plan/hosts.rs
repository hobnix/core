//! What each usable service wants, host by host.

use super::inputs::{self, Place, PlanTexts, Proxy};
use super::{DEAD_END, LOGIN_PATH, LOGIN_SERVICE, Line, Want, usable};
use crate::ops::net::services::descriptor::Descriptor;
use crate::ops::net::services::valid::Rules;
use std::collections::{BTreeMap, BTreeSet};
use toml::Value;

/// The plan while it is made.
pub(super) struct Plan<'a> {
    services: &'a [(String, Option<Descriptor>)],
    rules: Rules,
    pub(super) proxy: Proxy,
    pub(super) is_local: bool,
    /// The routes the proxy has.
    pub(super) have: Vec<(Place, String)>,
    pub(super) owned: BTreeSet<Place>,
    addresses: BTreeMap<String, String>,
    pub(super) explicit: BTreeMap<String, String>,
    /// What hs wrote into the host files, when the proxy says.
    pub(super) specs: Option<BTreeMap<String, BTreeSet<String>>>,
    /// The places a service speaks for.
    pub(super) claimed: BTreeSet<Place>,
    pub(super) wants: Vec<Want>,
    /// host to the spec lines of logins and headers.
    pub(super) extras: BTreeMap<String, Vec<Vec<String>>>,
    pub(super) lines: Vec<Line>,
}

/// One service on the proxy.
struct Wanting<'a> {
    name: &'a str,
    service: &'a Descriptor,
    target: String,
    /// The address and port of the login service.
    login: Option<String>,
}

fn once(list: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    list.filter(|name| seen.insert(name.clone())).collect()
}

impl<'a> Plan<'a> {
    pub(super) fn new(services: &'a [(String, Option<Descriptor>)], texts: &PlanTexts) -> Plan<'a> {
        Plan {
            services,
            rules: Rules::new(),
            proxy: Proxy::new(&texts.info),
            is_local: texts.is_local,
            have: inputs::routes(&texts.routes, texts.is_local),
            owned: inputs::owned(&texts.owned),
            addresses: inputs::addresses(&texts.addresses),
            explicit: inputs::explicit(&texts.explicit),
            specs: texts.specs.as_deref().map(inputs::specs),
            claimed: BTreeSet::new(),
            wants: Vec::new(),
            extras: BTreeMap::new(),
            lines: Vec::new(),
        }
    }

    fn say(&mut self, act: &'static str, hosts: &str, service: &str, note: String) {
        let line = Line::new(act, [hosts, "-"], "-", service, note);
        self.lines.push(line);
    }

    pub(super) fn collect(&mut self) {
        let services = self.services;
        let want_key = if self.is_local {
            "local-proxy"
        } else {
            "reverse-proxy"
        };
        for (name, service) in services {
            let service = usable(&self.rules, services, name).and(service.as_ref());
            let Some(service) = service else {
                let note = "fix the descriptor: hs services check".to_string();
                self.say("invalid", "-", name, note);
                continue;
            };
            if service.wants().iter().any(|want| want == want_key) {
                self.one_service(name, service);
            }
        }
    }

    fn hosts_of(&self, name: &str, service: &Descriptor) -> Vec<String> {
        let full = service.list("fqdn");
        // a public name replaces the default <name>.<domain> label on the public proxy
        if !self.is_local && !full.is_empty() && service.value("names").is_none() {
            return once(full.into_iter());
        }
        let names = service.names(name);
        let labelled = names.iter().flat_map(|label| {
            let domains = self.proxy.domains.iter();
            domains.map(move |domain| format!("{label}.{domain}"))
        });
        let full = if self.is_local { Vec::new() } else { full };
        once(labelled.chain(full))
    }

    fn address_of(&self, service: &Descriptor) -> Option<String> {
        service.filled("host").or_else(|| {
            let container = service.filled("container")?;
            self.addresses.get(&container).cloned()
        })
    }

    /// The address and port of the login service, when it can be used.
    fn login_target(&self) -> Option<String> {
        let login = usable(&self.rules, self.services, LOGIN_SERVICE)?;
        let address = self
            .address_of(login)
            .filter(|address| !address.is_empty())?;
        Some(format!("{address}:{}", login.port_or_none()))
    }

    /// A service that must not be on a public proxy: its routes there are violations.
    fn keep_out(&mut self, name: &str, exposure: &str, hosts: &[String]) {
        let why = if exposure == "never-public" {
            "never-public"
        } else {
            "private-ok"
        };
        for host in hosts {
            let mut is_routed = false;
            for (place, target) in &self.have {
                if place.0 == *host {
                    is_routed = true;
                    self.claimed.insert(place.clone());
                    let note = format!("{why} service has a route on the public proxy");
                    let at = [place.0.as_str(), place.1.as_str()];
                    self.lines
                        .push(Line::new("violation", at, target, name, note));
                }
            }
            if !is_routed {
                let proxy = &self.proxy.given_name;
                let note = format!("{why}: no route on the public proxy {proxy}");
                self.lines
                    .push(Line::new("blocked", [host, "/"], "-", name, note));
            }
        }
    }

    fn one_service(&mut self, name: &str, service: &Descriptor) {
        let exposure = service.exposure();
        let address = self.address_of(service);
        let hosts = self.hosts_of(name, service);
        if hosts.is_empty() {
            let note = if self.is_local {
                "no local domain: the gateway proxy needs adDomain in machine.toml"
            } else {
                "no host name: the proxy has no domain (hs config set proxyDomains) and the service no fqdn"
            };
            self.say("blocked", "-", name, note.to_string());
            return;
        }
        if self.proxy.is_public && exposure != "public-ok" {
            self.keep_out(name, &exposure, &hosts);
            return;
        }
        let Some(address) = address else {
            let container = service.filled("container").unwrap_or_default();
            let note = format!("no address for {container} (is it running?)");
            self.say("unresolved", &hosts.join(","), name, note);
            return;
        };
        let mut target = format!("{address}:{}", service.port_or_none());
        if self.is_local && service.value("scheme").and_then(Value::as_str) == Some("https") {
            target = format!("https://{target}");
        }
        let login = if self.is_public() && service.filled("auth").is_some() {
            let found = self.login_target();
            if found.is_none() {
                // never route a service that wants a login without the thing that asks for it
                let note = "auth needs the authentik service (hs recipe authentik)".to_string();
                self.say("blocked", &hosts.join(","), name, note);
                let routed = self.have.iter().map(|(place, _)| place);
                let theirs = routed.filter(|place| hosts.contains(&place.0)).cloned();
                self.claimed.extend(theirs);
                return;
            }
            found
        } else {
            None
        };
        let wanting = Wanting {
            name,
            service,
            target,
            login,
        };
        for host in &hosts {
            self.one_host(&wanting, host);
        }
    }

    /// The keys a recipe offers (public paths, login, headers) count only for the public slot of a public proxy.
    fn is_public(&self) -> bool {
        self.proxy.is_public && !self.is_local
    }

    fn one_host(&mut self, wanting: &Wanting<'_>, host: &str) {
        let service = wanting.service;
        let is_public = self.is_public();
        let list = |key: &str| {
            if is_public {
                service.list(key)
            } else {
                Vec::new()
            }
        };
        let paths = list("public_paths");
        let target = wanting.target.as_str();
        if paths.is_empty() {
            self.want([host, "/"], target, wanting.name, false);
        } else {
            self.want([host, "/"], DEAD_END, wanting.name, false);
            for path in &paths {
                self.want([host, path], target, wanting.name, false);
            }
        }
        for path in list("blocked_paths") {
            self.want([host, &path], DEAD_END, wanting.name, true);
        }
        if let Some(login) = wanting
            .login
            .as_deref()
            .filter(|_| self.proxy.renders("auth"))
        {
            // the callback of the login is owned by the service that has auth
            self.want([host, LOGIN_PATH], login, wanting.name, true);
        }
        if !is_public {
            return;
        }
        if self.specs.is_some() {
            self.note_extras(wanting, host);
        }
        self.by_hand(wanting, host);
    }

    /// The spec lines of the logins and headers of a host file.
    fn note_extras(&mut self, wanting: &Wanting<'_>, host: &str) {
        let Wanting { name, service, .. } = *wanting;
        let mut lines: Vec<Vec<String>> = Vec::new();
        let line = |fields: &[&str]| fields.iter().map(|field| (*field).to_string()).collect();
        if let Some(login) = wanting
            .login
            .as_deref()
            .filter(|_| self.proxy.renders("auth"))
        {
            lines.push(line(&["auth", name, login]));
            for path in service.list("auth_skip") {
                lines.push(line(&["skip", name, &path]));
            }
        }
        if self.proxy.renders("headers") {
            for (kind, key) in [("reqh", "request_headers"), ("resh", "response_headers")] {
                for entry in service.list(key) {
                    let (header, value) = entry.split_once(':').unwrap_or((&entry, ""));
                    lines.push(line(&[kind, name, header.trim(), value.trim()]));
                }
            }
        }
        self.extras
            .entry(host.to_string())
            .or_default()
            .extend(lines);
    }

    /// What the proxy cannot make and a person sets by hand.
    fn by_hand(&mut self, wanting: &Wanting<'_>, host: &str) {
        let Wanting { name, service, .. } = *wanting;
        let proxy = self.proxy.name.clone();
        if !self.proxy.renders("headers") {
            for (kind, key) in [
                ("request", "request_headers"),
                ("response", "response_headers"),
            ] {
                for entry in service.list(key) {
                    let note =
                        format!("{kind} header {entry} ({proxy}: set it by hand on this rule)");
                    self.lines
                        .push(Line::new("manual", [host, "/"], "-", name, note));
                }
            }
        }
        if let Some(login) = wanting
            .login
            .as_deref()
            .filter(|_| !self.proxy.renders("auth"))
        {
            // the callback route a person made by hand belongs to this service
            self.claimed
                .insert((host.to_string(), LOGIN_PATH.to_string()));
            let skipped = service.list("auth_skip");
            let skip = if skipped.is_empty() {
                String::new()
            } else {
                format!(", skip {}", skipped.join(","))
            };
            let note = format!(
                "forward auth to {login}{LOGIN_PATH}/auth/traefik{skip} ({proxy}: set it by hand)"
            );
            self.lines
                .push(Line::new("manual", [host, "/"], "-", name, note));
        }
    }

    fn asks_login(&self, name: &str) -> bool {
        usable(&self.rules, self.services, name)
            .is_some_and(|service| service.filled("auth").is_some())
    }

    /// Put one wish down. The dead end of a paths-only service's root is weak and loses to anything; a blocked path is strong: it beats a
    /// real target of another service (that one gets a conflict line); two real targets conflict.
    fn want(&mut self, at: [&str; 2], target: &str, name: &str, is_strong: bool) {
        let place = (at[0].to_string(), at[1].to_string());
        let Some(position) = self.wants.iter().position(|want| want.place == place) else {
            self.wants.push(Want {
                place,
                target: target.to_string(),
                service: name.to_string(),
                is_strong,
            });
            return;
        };
        let Some(current) = self.wants.get(position) else {
            return;
        };
        let (held, owner, was_strong) = (
            current.target.clone(),
            current.service.clone(),
            current.is_strong,
        );
        // the same target, but only one of the two asks for a login: the other's rule would be wrong or open
        let half_open = !self.is_local
            && held == target
            && target != DEAD_END
            && owner != name
            && self.asks_login(&owner) != self.asks_login(name);
        let conflict =
            |wanted: &str, by: &str, note: String| Line::new("conflict", at, wanted, by, note);
        let (next_target, next_owner, next_strong) = if half_open {
            let note = format!("also wanted by {owner} with {held}, but only one of them has auth");
            self.lines.push(conflict(target, name, note));
            return;
        } else if held == target {
            (held, owner, was_strong || is_strong)
        } else if held == DEAD_END && !was_strong {
            (target.to_string(), name.to_string(), is_strong)
        } else if target == DEAD_END && !is_strong {
            return;
        } else if target == DEAD_END {
            self.lines
                .push(conflict(&held, &owner, format!("blocked by {name}")));
            (target.to_string(), name.to_string(), true)
        } else {
            let note = format!("also wanted by {owner} with {held}");
            self.lines.push(conflict(target, name, note));
            return;
        };
        if let Some(kept) = self.wants.get_mut(position) {
            kept.target = next_target;
            kept.service = next_owner;
            kept.is_strong = next_strong;
        }
    }
}

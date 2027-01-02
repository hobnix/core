//! The `proxy` rows of `ports list`: the targets of the rules of Zoraxy, read from its files inside the instance, else the connections it
//! has open right now.

use super::ports::{Address, Lists};
use super::row;
use crate::locks::InstanceName;
use crate::system::Host;
use regex::Regex;
use std::collections::BTreeSet;

/// The rule files of Zoraxy, each after a line `## <file>`. A fixed command: nothing a person typed is in it.
const RULES: &str = r###"find / -xdev -path "*/conf/proxy/*.config" -type f 2>/dev/null | while read -r f; do echo "## $f"; cat "$f"; echo; done"###;

/// One target: where the knowledge comes from, the host name of the rule, the target host and port.
struct ProxyTarget {
    source: &'static str,
    domain: String,
    host: String,
    port: String,
}

/// One row per target; empty when the proxy is not running.
pub(super) fn lines(host: &Host, lists: &Lists, instances: &[Address]) -> String {
    let name = host.net_reads().proxy_instance();
    if !instances.iter().any(|row| row.running && row.name == name) {
        return String::new();
    }
    let Ok(proxy) = InstanceName::try_from(name) else {
        return String::new();
    };
    let own = host.net_reads().host_addresses();
    let mut lines = String::new();
    for target in targets(host, &proxy) {
        let place = instances
            .iter()
            .find(|row| row.ip == target.host)
            .map(|found| found.name.as_str())
            .or_else(|| own.contains(&target.host).then_some("host"))
            .or_else(|| {
                let named = instances.iter().find(|found| found.name == target.host)?;
                Some(named.name.as_str())
            });
        let (place, status, note) = match place {
            None => ("?", "unknown", target.host.clone()),
            Some(place) => match lists.admin(place, &target.port) {
                Some((label, severity)) if severity == "info" => (place, "info", label),
                Some((label, _)) => (place, "WARN", label),
                None => (place, "ok", "-".to_string()),
            },
        };
        let (port, domain) = (&target.port, &target.domain);
        row(
            &mut lines,
            &[
                "proxy",
                place,
                "tcp",
                port,
                domain,
                target.source,
                status,
                &note,
            ],
        );
    }
    lines
}

fn targets(host: &Host, proxy: &InstanceName) -> Vec<ProxyTarget> {
    let incus = host.incus();
    let rules = incus.exec(proxy, &["sh", "-c", RULES]).unwrap_or_default();
    if rules.lines().any(|line| line.starts_with("## ")) {
        return rule_targets(&rules);
    }
    let command = ["ss", "-H", "-tn", "state", "established"];
    live_targets(&incus.exec(proxy, &command).unwrap_or_default())
}

/// The targets of the rule files. A rule without a port means 80.
fn rule_targets(rules: &str) -> Vec<ProxyTarget> {
    let domains = Regex::new(r#""RootOrMatchingDomain" *: *"([^"]*)""#);
    let origins = Regex::new(r#""(?:OriginIpOrDomain|Domain)" *: *"([^"]+)""#);
    let (Ok(domains), Ok(origins)) = (domains, origins) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let (mut domain, mut pending) = (String::new(), Vec::<String>::new());
    // one line more than the text has, so that the last file is closed too
    for line in rules.lines().chain(["## "]) {
        if line.starts_with("## ") {
            for target in pending.drain(..) {
                found.push(rule_target(&target, &domain));
            }
            domain.clear();
            continue;
        }
        for captures in domains.captures_iter(line) {
            domain = captures.get(1).map_or("", |name| name.as_str()).to_string();
        }
        for captures in origins.captures_iter(line) {
            pending.extend(captures.get(1).map(|target| target.as_str().to_string()));
        }
    }
    found
}

fn rule_target(target: &str, domain: &str) -> ProxyTarget {
    let bare = target
        .strip_prefix("http://")
        .or_else(|| target.strip_prefix("https://"))
        .unwrap_or(target);
    let bare = bare.split('/').next().unwrap_or("");
    let numbered = |(_, port): &(&str, &str)| {
        !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
    };
    let (host, port) = bare
        .rsplit_once(':')
        .filter(numbered)
        .unwrap_or((bare, "80"));
    ProxyTarget {
        source: "rules",
        domain: if domain.is_empty() { "-" } else { domain }.to_string(),
        host: host.to_string(),
        port: port.to_string(),
    }
}

/// What the proxy is talking to right now: outgoing connections (a high local port) to a low port, each once.
fn live_targets(connections: &str) -> Vec<ProxyTarget> {
    let mut seen = BTreeSet::new();
    for line in connections.lines() {
        let mut words = line.split_whitespace().skip(2);
        let (Some(local), Some(peer)) = (words.next(), words.next()) else {
            continue;
        };
        let port_of = |address: &str| {
            let port = address.rsplit(':').next().unwrap_or("");
            port.parse::<u32>().unwrap_or(0)
        };
        let host = peer.rsplit_once(':').map_or(peer, |(host, _)| host);
        if port_of(local) >= 32_768 && port_of(peer) < 32_768 {
            seen.insert((host.to_string(), port_of(peer).to_string()));
        }
    }
    seen.into_iter()
        .map(|(host, port)| ProxyTarget {
            source: "live",
            domain: "-".to_string(),
            host,
            port,
        })
        .collect()
}

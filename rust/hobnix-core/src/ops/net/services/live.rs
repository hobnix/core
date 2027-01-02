//! The reads that ask the proxy: `services plan` (also `routes` and `local-routes`) and `services tiles` (`plan --plain` and `tiles`
//! of scripts/services.sh).

use super::descriptor::{Descriptor, all};
use super::plan::{PlanTexts, plan_lines};
use super::valid::Rules;
use crate::ops::net::{CALLERS, NetRows, gateway, row};
use crate::ops::parts::list::is_on;
use crate::ops::{Declaration, Field, FieldKind, NoInput, Read, Role, Target};
use crate::system::{Host, ProviderQuestion};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

mod addresses;

pub(super) use addresses::addresses;

/// What was gathered for the planner.
enum Gathered {
    /// No reverse proxy, or it did not answer.
    Nothing,
    Reports {
        texts: PlanTexts,
        variant: String,
    },
}

/// `gather` of scripts/services.sh.
fn gather(host: &Host, is_local: bool) -> Result<Gathered> {
    let proxy = host.proxy();
    let variant = if is_local {
        "traefik".to_string()
    } else {
        host.parts().setting("reverseProxy")?.unwrap_or_default()
    };
    if !proxy.has_provider(&variant)
        || (variant == "traefik-public" && !is_local && !is_on("gateway", host)?)
    {
        return Ok(Gathered::Nothing);
    }
    let ask = |question| proxy.ask(&variant, question);
    let Some(info) = ask(ProviderQuestion::Info) else {
        return Ok(Gathered::Nothing);
    };
    if is_local && info.lines().any(|line| line == "public\tyes") {
        return Err(Error::refused(
            "The local proxy must never be public: its provider says it is.",
        ));
    }
    let owned = ask(ProviderQuestion::Owned).unwrap_or_default();
    let Some(routes) = ask(ProviderQuestion::Routes) else {
        return Ok(Gathered::Nothing);
    };
    // host mode: the provider writes whole hosts and tells what it wrote
    let renders_hosts = info.lines().any(|line| {
        line.strip_prefix("features\t")
            .is_some_and(|list| list.split(',').any(|one| matches!(one, "auth" | "headers")))
    });
    let specs =
        (!is_local && renders_hosts).then(|| ask(ProviderQuestion::Specs).unwrap_or_default());
    let explicit = if is_local && is_on("ad", host)? {
        proxy.dns_records()
    } else {
        String::new()
    };
    let texts = PlanTexts {
        info,
        routes,
        addresses: addresses(host),
        owned,
        specs,
        explicit,
        is_local,
    };
    Ok(Gathered::Reports { texts, variant })
}

/// The plan as `hs sys services plan` prints it.
fn plan(host: &Host, is_local: bool) -> Result<String> {
    if is_local && !is_on("gateway", host)? {
        return Ok("status\toff\n".to_string());
    }
    let Gathered::Reports { texts, variant } = gather(host, is_local)? else {
        return Ok("status\tnone\n".to_string());
    };
    let mut lines = plan_lines(host, &texts);
    // in api mode the API and the rule files must tell the same story, else nothing should be written on the strength of the API
    let check = host.proxy().ask(&variant, ProviderQuestion::Check);
    let check = check.unwrap_or_default();
    let check = check.trim_end_matches('\n');
    if check.starts_with("differ") {
        let counts = check.split_once('\t').map_or(check, |(_, counts)| counts);
        let note = format!(
            "the API and the rule files list different routes ({})",
            counts.replace('\t', "/")
        );
        row(&mut lines, &["warn", "-", "-", "-", "-", &note]);
    }
    Ok(lines)
}

/// The input of `services plan`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanInput {
    /// The local names of the gateway proxy, not the public proxy.
    #[serde(default)]
    pub(crate) local: bool,
}

/// The operation `services plan`.
pub(crate) struct Plan;

impl Read for Plan {
    type Input = PlanInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "services plan",
        summary: "The routes of a proxy against the services",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "local",
        kind: FieldKind::Boolean,
        help: "The local names of the gateway proxy",
        is_required: false,
        is_positional: false,
    }];

    fn targets(_input: &PlanInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &PlanInput, host: &Host) -> Result<NetRows> {
        plan(host, input.local).map(NetRows)
    }
}

/// The operation `services tiles`.
pub(crate) struct Tiles;

impl Read for Tiles {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "services tiles",
        summary: "The dashboard tiles: group, title, link, description, icon and name",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        tiles(host).map(NetRows)
    }
}

/// Where the published services are: service to host, from the `ok` lines of the plan for a root.
fn published(plan: &str) -> Vec<(&str, &str)> {
    plan.lines()
        .filter_map(
            |line| match line.split('\t').collect::<Vec<_>>().as_slice() {
                ["ok", host, "/", target, service, ..] if *target != "127.0.0.1:1" => {
                    Some((*service, *host))
                }
                _ => None,
            },
        )
        .collect()
}

fn tiles(host: &Host) -> Result<String> {
    let (plan, is_public) = match gather(host, false)? {
        Gathered::Reports { texts, .. } => {
            let is_public = !texts.info.lines().any(|line| {
                line.strip_prefix("public\t")
                    .is_some_and(|value| value != "yes")
            });
            (plan_lines(host, &texts), is_public)
        }
        Gathered::Nothing => (String::new(), true),
    };
    let local_names = if is_on("gateway", host)? {
        gateway::local_domain(host)?
    } else {
        None
    };
    let places = Places {
        hosts: published(&plan),
        addresses: addresses(host),
        local_names,
        is_public,
    };
    let rules = Rules::new();
    let mut lines = String::new();
    for (name, service) in all(host) {
        let Some(service) = service.filter(|service| rules.is_valid(&name, service)) else {
            continue;
        };
        if service.wants().iter().any(|want| want == "dashboard") {
            tile(&places, &name, &service, &mut lines);
        }
    }
    Ok(lines)
}

/// Where a service can be reached.
struct Places<'a> {
    hosts: Vec<(&'a str, &'a str)>,
    addresses: String,
    local_names: Option<String>,
    is_public: bool,
}

impl Places<'_> {
    /// The published host, else the local name, else the address and port.
    fn link(&self, name: &str, service: &Descriptor) -> Option<String> {
        if let Some((_, public)) = self.hosts.iter().find(|(owner, _)| *owner == name) {
            let scheme = if self.is_public { "https" } else { "http" };
            return Some(format!("{scheme}://{public}"));
        }
        let address = address_of(service, &self.addresses)?;
        let wants_local = service.wants().iter().any(|want| want == "local-proxy");
        if let Some(domain) = self.local_names.as_ref().filter(|_| wants_local) {
            let label = service.names(name).into_iter().next();
            return Some(format!(
                "http://{}.{domain}",
                label.unwrap_or_else(|| name.into())
            ));
        }
        let scheme = service.text("scheme").unwrap_or_else(|| "http".into());
        let port = service.port_or_none();
        let port = if matches!(port.as_str(), "80" | "443") {
            String::new()
        } else {
            format!(":{port}")
        };
        Some(format!("{scheme}://{address}{port}"))
    }
}

/// The line of one tile; none without an address.
fn tile(places: &Places<'_>, name: &str, service: &Descriptor, lines: &mut String) {
    let Some(link) = places.link(name, service) else {
        return;
    };
    let text = |key: &str, otherwise: &str| service.text(key).unwrap_or_else(|| otherwise.into());
    // no empty field: a reader that splits on tabs in bash skips an empty one and shifts the rest
    let description = service.filled("description").unwrap_or_else(|| "-".into());
    row(
        lines,
        &[
            &text("group", "Apps"),
            &text("title", name),
            &link,
            &description,
            &text("icon", "mdi-application"),
            name,
        ],
    );
}

/// `host` of a service, else the address of its container.
pub(super) fn address_of(service: &Descriptor, addresses: &str) -> Option<String> {
    service.filled("host").or_else(|| {
        let container = service.filled("container")?;
        let found = addresses
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .find(|(name, _)| *name == container);
        found.map(|(_, address)| address.to_string())
    })
}

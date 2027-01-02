//! The plain reads of the services: `services list`, `services show <name>` and `services app` (`list --plain`, `show` and `apps` of
//! scripts/services.py). What a proxy has and should have (`plan`, `routes`, `tiles`, `stats`) and every change stay in the scripts.

use super::{CALLERS, NetRows, row};
use crate::ops::{Declaration, Field, FieldKind, NoInput, Read, Role, Target};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

pub(super) mod descriptor;
mod live;
mod plan;
mod stats;
mod valid;

pub(crate) use live::{Plan, Tiles};
pub use plan::{PlanTexts, plan_lines};
pub(crate) use stats::Stats;

use descriptor::{Descriptor, all};

/// The operation `services list`.
pub(crate) struct List;

impl Read for List {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "services list",
        summary: "The services: name, title, target, exposure, names and wants",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        let mut lines = String::new();
        for (name, service) in all(host) {
            let listed = listed(&name, service.as_ref());
            row(&mut lines, &listed.each_ref().map(String::as_str));
        }
        Ok(NetRows(lines))
    }
}

/// name, title, target, exposure, names, wants; a file that cannot be read says so.
pub(super) fn listed(name: &str, service: Option<&Descriptor>) -> [String; 6] {
    let dash = || "-".to_string();
    let Some(service) = service else {
        return [
            name.to_string(),
            name.to_string(),
            "(unreadable)".to_string(),
            dash(),
            dash(),
            dash(),
        ];
    };
    [
        name.to_string(),
        service.text("title").unwrap_or_else(|| name.to_string()),
        format!("{}:{}", service.machine_or_none(), service.port_or_none()),
        service.exposure(),
        or_dash(&service.names(name).join(",")),
        or_dash(&service.wants().join(",")),
    ]
}

fn or_dash(text: &str) -> String {
    if text.is_empty() {
        "-".to_string()
    } else {
        text.to_string()
    }
}

/// The operation `services app`.
pub(crate) struct Apps;

impl Read for Apps {
    type Input = NoInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "services app",
        summary: "The services as the Apps page shows them",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<NetRows> {
        let mut lines = String::new();
        let yes = |is: bool| if is { "yes" } else { "no" };
        for (name, service) in all(host) {
            let Some(service) = service else {
                continue;
            };
            let container = service.filled("container").unwrap_or_else(|| "-".into());
            let title = service.filled("title").unwrap_or_else(|| name.clone());
            let full_names = or_dash(&service.list("fqdn").join(","));
            let exposure = service.exposure();
            let wants = service.wants();
            let wanted = |want: &str| yes(wants.iter().any(|one| one == want));
            row(
                &mut lines,
                &[
                    &name,
                    &container,
                    &title,
                    wanted("local-proxy"),
                    wanted("reverse-proxy"),
                    &full_names,
                    &exposure,
                    yes(service.is_admin()),
                ],
            );
        }
        Ok(NetRows(lines))
    }
}

/// The input of `services show`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShowInput {
    /// The name of the service.
    #[serde(default)]
    pub(crate) name: String,
}

/// The operation `services show`.
pub(crate) struct Show;

impl Read for Show {
    type Input = ShowInput;
    type Output = NetRows;

    const DECLARATION: Declaration = Declaration {
        name: "services show",
        summary: "One service, as key and value lines",
        role: Role::Viewer,
        callers: CALLERS,
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "name",
        kind: FieldKind::Text,
        help: "The name of a service",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &ShowInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &ShowInput, host: &Host) -> Result<NetRows> {
        let service = all(host)
            .into_iter()
            .find(|(name, _)| *name == input.name)
            .and_then(|(_, service)| service)
            .filter(|service| !service.is_empty())
            .ok_or_else(|| Error::missing(format!("{} is not a service", input.name)))?;
        let mut lines = String::new();
        for (key, value) in shown(&input.name, &service) {
            let value = value.replace(['\t', '\n'], " ");
            row(&mut lines, &[key, &or_dash(&value)]);
        }
        Ok(NetRows(lines))
    }
}

/// The keys of the edit form with their values; a list is joined by commas, headers by ` | `.
fn shown(name: &str, service: &Descriptor) -> [(&'static str, String); 20] {
    let text = |key: &str| service.text(key).unwrap_or_default();
    let list = |key: &str| service.list(key).join(",");
    let headers = |key: &str| service.list(key).join(" | ");
    let container = service.filled("container");
    let place = if container.is_some() {
        "container"
    } else {
        "host"
    };
    let machine = container.or_else(|| service.filled("host"));
    let scheme = service.text("scheme").unwrap_or_else(|| "http".into());
    [
        ("name", name.to_string()),
        ("title", text("title")),
        ("where", place.to_string()),
        ("machine", machine.unwrap_or_default()),
        ("port", text("port")),
        ("scheme", scheme),
        ("names", service.names(name).join(",")),
        ("fqdn", list("fqdn")),
        ("exposure", service.exposure()),
        ("public_paths", list("public_paths")),
        ("blocked_paths", list("blocked_paths")),
        ("auth", text("auth")),
        ("auth_skip", list("auth_skip")),
        ("request_headers", headers("request_headers")),
        ("response_headers", headers("response_headers")),
        ("icon", text("icon")),
        ("group", text("group")),
        ("description", text("description")),
        ("health", text("health")),
        ("want", service.wants().join(",")),
    ]
}

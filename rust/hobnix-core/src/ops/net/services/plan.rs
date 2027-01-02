//! The planner (`make_plan` of scripts/services.py): the routes the proxy has against what the services want, as the lines
//! `act host path target service note`. It reads nothing and changes nothing; tests/services-plan.sh holds it against the script.
//!
//! What it must never do: give a `never-public` or `private-ok` service a route on a public proxy, route a service that wants a login
//! without the thing that asks for it, or call a route that hs did not make its own.

use super::descriptor::{Descriptor, all};
use super::valid::Rules;
use crate::system::Host;

mod hosts;
mod inputs;
mod report;

use inputs::Place;
pub use inputs::PlanTexts;

/// The target that answers nothing.
const DEAD_END: &str = "127.0.0.1:1";
/// The service that asks for the logins.
const LOGIN_SERVICE: &str = "authentik";
const LOGIN_PATH: &str = "/outpost.goauthentik.io";

/// One line of the plan.
struct Line {
    act: &'static str,
    host: String,
    path: String,
    target: String,
    service: String,
    note: String,
}

impl Line {
    fn new(act: &'static str, place: [&str; 2], target: &str, service: &str, note: String) -> Line {
        let [host, path] = place.map(str::to_string);
        Line {
            act,
            host,
            path,
            target: target.to_string(),
            service: service.to_string(),
            note,
        }
    }
}

/// What a service wants at one place.
struct Want {
    place: Place,
    target: String,
    service: String,
    /// A blocked path or the callback of a login: it beats a real target.
    is_strong: bool,
}

/// The lines for these sources and the service files of this server.
#[must_use]
pub fn plan_lines(host: &Host, texts: &PlanTexts) -> String {
    let services = all(host);
    let mut plan = hosts::Plan::new(&services, texts);
    plan.collect();
    plan.compare();
    plan.leftovers();
    plan.differing_hosts();
    let mut lines = String::new();
    for line in plan.lines {
        let fields = [
            line.act,
            &line.host,
            &line.path,
            &line.target,
            &line.service,
            &line.note,
        ];
        lines.push_str(&fields.join("\t"));
        lines.push('\n');
    }
    lines
}

/// The services that may be used, by name.
fn usable<'a>(
    rules: &Rules,
    services: &'a [(String, Option<Descriptor>)],
    name: &str,
) -> Option<&'a Descriptor> {
    let (_, service) = services.iter().find(|(known, _)| known == name)?;
    service
        .as_ref()
        .filter(|service| rules.is_valid(name, service))
}

//! `pkg bundle`: installs capability packages with what they require, switches them on and rebuilds, as one job that stops at the
//! first failure (`scripts/pkg-bundle.sh`, the Optional parts step of the first-run wizard). The order and the refusals are in
//! [`resolve`]; the rebuild is rebuild.sh, which gets the job's lock over all instances (ADR 0038 JR33), so that a refused
//! rebuild cannot leave another command half way in between.

pub(crate) mod resolve;
#[cfg(test)]
mod tests;

use self::resolve::{Inputs, Offer, Order};
use super::capabilities::PkgCapabilities;
use super::install::{self, refused};
use super::repos;
use crate::Result;
use crate::locks::ConfigFile;
use crate::ops::effect::rebuild_sentence;
use crate::ops::parts::list::part_rows;
use crate::ops::parts::switch::{PartsSwitch, SwitchInput, capabilities_of};
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, NoInput, Plan, Read, Resource, Role, RunMode, SysLines, Target,
    TimeRule,
};
use crate::system::Host;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The operation `pkg bundle`.
pub(crate) struct PkgBundle;

/// The packages, as one comma list.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BundleInput {
    names: String,
}

/// What was asked and what follows from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BundleFacts {
    picked: Vec<String>,
    #[serde(flatten)]
    order: Order,
}

/// At most 16 names `^[a-z0-9][a-z0-9-]{0,40}$`, each once.
fn picked(input: &BundleInput) -> Result<Vec<String>> {
    let names: Vec<&str> = input.names.split(',').collect();
    let is_name = |name: &&str| {
        name.len() <= 41
            && name.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    if names.len() > 16 || !names.iter().all(is_name) {
        return Err(refused(
            Some("name.invalid"),
            "give the packages as one comma list of names".to_string(),
        ));
    }
    let mut seen = BTreeSet::new();
    Ok(names
        .into_iter()
        .filter(|name| seen.insert(*name))
        .map(str::to_string)
        .collect())
}

/// A bundle ends in a rebuild and reads signed releases.
fn check_machine(host: &Host) -> Result<()> {
    if host.status_reads().is_locked_marker_there()? {
        return Err(refused(
            Some("pkg.storage-locked"),
            "The storage is locked: unlock it first (hs unlock), a rebuild would refuse."
                .to_string(),
        ));
    }
    if !host.bundle_tools().is_online()? {
        return Err(refused(
            Some("pkg.no-network"),
            "This needs the network (installing reads the signed releases, the rebuild the binary cache). Skip this step and add parts later with hs pkg install."
                .to_string(),
        ));
    }
    Ok(())
}

fn inputs(host: &Host) -> Result<Inputs> {
    let offered = PkgCapabilities::read(&NoInput, host)?.sys_lines();
    Ok(Inputs {
        offers: offered.lines().filter_map(Offer::from_line).collect(),
        added: repos::added(host)?
            .into_iter()
            .map(|repository| repository.name)
            .collect(),
        parts: part_rows(host)?,
        listed: capabilities_of(host)?,
    })
}

fn facts(input: &BundleInput, host: &Host) -> Result<BundleFacts> {
    let picked = picked(input)?;
    check_machine(host)?;
    let order = resolve::order(&picked, &inputs(host)?)?;
    if order.install.is_empty() && order.enable.is_empty() {
        return Err(refused(
            Some("pkg.nothing-to-do"),
            format!("{} installed and on already.", picked.join(", ")),
        ));
    }
    Ok(BundleFacts { picked, order })
}

impl Change for PkgBundle {
    type Input = BundleInput;
    type Facts = BundleFacts;
    const DECLARATION: Declaration = Declaration {
        name: "pkg bundle",
        summary: "Install capability packages, switch them on and rebuild",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Normal,
        cancel: CancelClass::Never,
        push_on_success: true,
        time_rule: TimeRule::LongestQuiet { seconds: 7200 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "Look at hs pkg list and hs sys parts list: what was installed stays; hs rebuild builds what is switched on.",
        },
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "names",
        help: "the packages, as one comma list",
        is_required: true,
        is_positional: true,
        kind: FieldKind::Text,
    }];

    fn targets(_input: &BundleInput) -> Vec<Target> {
        [
            Resource::Instances,
            Resource::Packages,
            Resource::Config(ConfigFile::MachineToml),
        ]
        .into_iter()
        .map(|resource| Target {
            resource,
            access: Access::Changes,
        })
        .collect()
    }

    fn row_key(_input: &BundleInput) -> Option<String> {
        Some("pkg-bundle".to_string())
    }

    fn plan(input: &BundleInput, host: &Host) -> Result<Plan<BundleFacts>> {
        let facts = facts(input, host)?;
        let order = &facts.order;
        let mut steps: Vec<String> = order
            .install
            .iter()
            .map(|fetch| format!("install {} {}", fetch.name, fetch.version))
            .collect();
        steps.extend(order.enable.iter().map(|name| format!("switch {name} on")));
        steps.push("rebuild the server".to_string());
        // why each unasked package is in it, then how the job runs
        let mut notes = order.why.clone();
        notes.push("One background job does all of it, in this order. If a step fails the job stops there: what was installed stays, off until you switch it on.".to_string());
        notes.push(rebuild_sentence(
            host.machine().rebuild_seconds()?.as_deref(),
        ));
        Ok(Plan {
            steps,
            notes,
            confirm: None,
            facts,
        })
    }

    fn apply(input: &BundleInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let order = facts(input, host)?.order;
        for fetch in &order.install {
            job.step(&format!("install {}", fetch.name), None)?;
            install::install(&fetch.name, Some(&fetch.repository), true, job, host)?;
        }
        for name in &order.enable {
            let switch = SwitchInput {
                action: "enable".to_string(),
                part: name.clone(),
            };
            PartsSwitch::plan(&switch, host)?;
            PartsSwitch::apply(&switch, job, host)?;
        }
        job.step("rebuild the server", None)?;
        let lock = job.instances_lock();
        if !host.bundle_tools().rebuild(lock)? {
            return Err(refused(
                None,
                "The rebuild failed: the parts are switched on in machine.toml; hs rebuild tries again."
                    .to_string(),
            ));
        }
        Ok(())
    }
}

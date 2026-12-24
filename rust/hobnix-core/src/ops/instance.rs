//! The operations on instances: containers and virtual machines.

mod list;
mod pools;
mod profiles;
#[cfg(test)]
mod reads_tests;
mod snapshots;
pub(crate) mod start;
pub(crate) mod stop;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use list::InstanceList;
pub(crate) use pools::InstancePools;
pub(crate) use profiles::InstanceProfiles;
pub(crate) use snapshots::InstanceSnapshots;
pub(crate) use start::InstanceStart;
pub(crate) use stop::InstanceStop;

use crate::locks::InstanceName;
use crate::ops::{
    Access, AfterInterrupt, CancelClass, ChangeDeclaration, Danger, Operation, Resource, RunMode,
    Target, TimeRule,
};
use crate::system::{Host, InstanceType};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The operations on instances.
pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation::read::<InstanceList>(),
        Operation::read::<InstancePools>(),
        Operation::read::<InstanceProfiles>(),
        Operation::read::<InstanceSnapshots>(),
        Operation::of_change::<InstanceStart>(),
        Operation::of_change::<InstanceStop>(),
    ]
}

/// The change half of start and stop: quick, safe to run again (the state is read from Incus, never from the record), and a push
/// when it ends (owner answer of 2026-12-04, #1339 step 11b).
const POWER: ChangeDeclaration = ChangeDeclaration {
    run: RunMode::Job,
    danger: Danger::Normal,
    cancel: CancelClass::AtSafePoint,
    push_on_success: true,
    // 10 minutes: bash waits without a limit and a VM can take minutes to shut down; this only ends a hung Incus call and its lock
    time_rule: TimeRule::Limit { seconds: 600 },
    after_interrupt: AfterInterrupt::SafeToRepeat,
};

/// The safety facts of a start or stop: that the instance is there and what it is. Not its running state: the watcher owns that,
/// and a job's state is apart from the app's (plan 5.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PowerFacts {
    /// Whether Incus knows the instance.
    pub(crate) exists: bool,
    /// `container` or `virtual-machine`.
    pub(crate) kind: String,
}

/// The one instance a start or stop changes.
fn changes(instance: &InstanceName) -> Vec<Target> {
    vec![Target {
        resource: Resource::Instance(instance.clone()),
        access: Access::Changes,
    }]
}

/// The facts of `instance`; refused with the two lines of the dry run (`manage-ct.sh`) when Incus does not know it, which
/// `hs sys ct plan` shows as two `reason` lines.
fn facts(instance: &InstanceName, host: &Host) -> Result<PowerFacts> {
    let found = host
        .incus()
        .instances()?
        .into_iter()
        .find(|known| known.name == instance.as_str());
    let Some(known) = found else {
        return Err(Error::refused(format!(
            "'{instance}' does not exist.\nFix: hs ct list"
        )));
    };
    let kind = match known.instance_type {
        InstanceType::VirtualMachine => "virtual-machine",
        InstanceType::Container => "container",
    };
    Ok(PowerFacts {
        exists: true,
        kind: kind.to_string(),
    })
}

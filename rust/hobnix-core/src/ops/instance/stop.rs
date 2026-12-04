//! `instance stop`: stops one instance as a job, and keeps it off at boot when asked. The plan has the steps of
//! `hs sys ct plan <ct> stop [--autostart off]` (scripts/ct-change.sh).

use super::{POWER, PowerFacts, changes, facts};
use crate::Result;
use crate::locks::InstanceName;
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, FieldKind, JobContext, Plan, Role,
    Target,
};
use crate::system::Host;
use serde::{Deserialize, Serialize};

/// The operation `instance stop`.
pub(crate) struct InstanceStop;

/// What to stop, and whether it stays off at boot.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StopInput {
    /// The instance.
    pub(crate) instance: InstanceName,
    /// Also take it out of the boot start (`boot.autostart` is unset).
    #[serde(default)]
    pub(crate) keep_off: bool,
}

const STOP: &str = "stop the instance";
const KEEP_OFF: &str = "keep it off at boot";

impl Change for InstanceStop {
    type Input = StopInput;
    type Facts = PowerFacts;
    const DECLARATION: Declaration = Declaration {
        name: "instance stop",
        summary: "Stop an instance",
        role: Role::AppManager,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const CHANGE: ChangeDeclaration = POWER;
    const FIELDS: &'static [Field] = &[
        Field {
            name: "instance",
            kind: FieldKind::Text,
            help: "The instance to stop",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "keep_off",
            kind: FieldKind::Boolean,
            help: "Also keep it off at boot",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(input: &StopInput) -> Vec<Target> {
        changes(&input.instance)
    }

    /// The key `hs_job` gives `hs ct <ct> stop`, also with `--autostart off` (scripts/ct-change.sh).
    fn row_key(input: &StopInput) -> Option<String> {
        Some(format!("ct {} stop", input.instance))
    }

    fn plan(input: &StopInput, host: &Host) -> Result<Plan<PowerFacts>> {
        let facts = facts(&input.instance, host)?;
        let mut steps = vec![STOP.to_string()];
        if input.keep_off {
            steps.push(KEEP_OFF.to_string());
        }
        // as the dry run: no note when nothing runs inside or the list cannot be read
        let users = host
            .scripts()
            .instance_users(&input.instance)
            .unwrap_or_default();
        let notes = if users.is_empty() {
            Vec::new()
        } else {
            vec![format!("Services that go down: {}", users.join(", "))]
        };
        Ok(Plan {
            steps,
            notes,
            confirm: None,
            facts,
        })
    }

    /// A stop that ends between the two steps leaves the boot start on; running it again finishes it.
    fn apply(input: &StopInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step(STOP, None)?;
        host.incus().stop(&input.instance)?;
        if input.keep_off {
            job.safe_point()?;
            job.step(KEEP_OFF, None)?;
            host.incus().unset_boot_autostart(&input.instance)?;
        }
        Ok(())
    }
}

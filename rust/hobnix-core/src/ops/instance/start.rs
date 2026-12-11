//! `instance start`: starts one instance as a job. The plan has the step of `hs sys ct plan <ct> start` (scripts/ct-change.sh).

use super::{POWER, PowerFacts, changes, facts};
use crate::Result;
use crate::locks::InstanceName;
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, FieldKind, JobContext, Plan, Role,
    Target,
};
use crate::system::Host;
use serde::{Deserialize, Serialize};

/// The operation `instance start`.
pub(crate) struct InstanceStart;

/// What to start.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StartInput {
    /// The instance.
    pub(crate) instance: InstanceName,
}

/// The one step, as the plan and the job name it.
const STEP: &str = "start the instance";

impl Change for InstanceStart {
    type Input = StartInput;
    type Facts = PowerFacts;
    const DECLARATION: Declaration = Declaration {
        name: "instance start",
        summary: "Start an instance",
        role: Role::AppManager,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const CHANGE: ChangeDeclaration = POWER;
    const FIELDS: &'static [Field] = &[Field {
        name: "instance",
        kind: FieldKind::Text,
        help: "The instance to start",
        is_required: true,
        is_positional: true,
    }];

    fn targets(input: &StartInput) -> Vec<Target> {
        changes(&input.instance)
    }

    /// The key `hs_job` gives `hs ct <ct> start` (scripts/ct-change.sh).
    fn row_key(input: &StartInput) -> Option<String> {
        Some(format!("ct {} start", input.instance))
    }

    fn plan(input: &StartInput, host: &Host) -> Result<Plan<PowerFacts>> {
        Ok(Plan {
            steps: vec![STEP.to_string()],
            notes: Vec::new(),
            confirm: None,
            facts: facts(&input.instance, host)?,
        })
    }

    fn apply(input: &StartInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step(STEP, None)?;
        host.incus().start(&input.instance)?;
        Ok(())
    }
}

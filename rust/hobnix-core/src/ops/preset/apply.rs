//! `preset apply`: sets the options of a preset that are not set yet (`hs sys preset start apply <name>`, scripts/preset-change.sh `start`,
//! which runs `preset.sh apply --yes`). Never overwrites: an option that is set, in machine.toml or as a setting, is kept.
//!
//! It runs inline (ADR 0046 C5) under the lock of machine.toml: the runner plans, takes the lock, plans again and refuses when the options
//! to set are not the same any more, so that nothing is written on a changed system. Every row is read and checked before the first write.
//! The writes are in the order of the plan, machine.toml first. When one fails the options before it stay set (there is no way back, as in the
//! script) and the refusal names the one that failed and those that were set.

use super::plan::{PresetPlanInput, PresetRefusal, load};
use crate::locks::ConfigFile;
use crate::ops::effect::rebuild_sentence;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The operation `preset apply`.
pub(crate) struct PresetApply;

/// An option the start sets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ToSet {
    /// The name of the option.
    pub(crate) key: String,
    /// The value as the plan shows it.
    pub(crate) value: String,
    /// True for an option of machine.toml, false for a runtime setting.
    pub(crate) in_machine: bool,
}

/// What the plan saw: the options that are not set yet, in the order they are written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ApplyFacts {
    /// The options to set.
    pub(crate) to_set: Vec<ToSet>,
}

/// The tag of the copy of machine.toml a write keeps (`machine.toml.before-preset`).
const TAG: &str = "preset";

impl Change for PresetApply {
    type Input = PresetPlanInput;
    type Facts = ApplyFacts;
    const DECLARATION: Declaration = Declaration {
        name: "preset apply",
        summary: "Set the options of a preset that are not set yet",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    /// A quick change of machine.toml and of settings, which never overwrites; starting it again sets what is left.
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Inline,
        danger: Danger::Normal,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 60 },
        after_interrupt: AfterInterrupt::SafeToRepeat,
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "action",
            kind: FieldKind::Text,
            help: "apply",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "name",
            kind: FieldKind::Text,
            help: "The name of the preset",
            is_required: true,
            is_positional: true,
        },
    ];

    fn targets(_input: &PresetPlanInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Config(ConfigFile::MachineToml),
            access: Access::Changes,
        }]
    }

    fn plan(input: &PresetPlanInput, host: &Host) -> Result<Plan<ApplyFacts>> {
        let (_, rows) = load(host, &input.action, &input.name)?;
        let mut to_set = Vec::new();
        for row in rows {
            if !row.is_set(host)? {
                to_set.push(ToSet {
                    key: row.key,
                    value: row.value,
                    in_machine: row.in_machine,
                });
            }
        }
        let steps = to_set
            .iter()
            .map(|option| format!("set {} = {}", option.key, option.value))
            .collect();
        let mut notes = Vec::new();
        if to_set.iter().any(|option| option.in_machine) {
            notes.push(rebuild_sentence(
                host.machine().rebuild_seconds()?.as_deref(),
            ));
        }
        Ok(Plan {
            steps,
            notes,
            confirm: None,
            facts: ApplyFacts { to_set },
        })
    }

    fn apply(input: &PresetPlanInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let (_, rows) = load(host, &input.action, &input.name)?;
        let mut done: Vec<String> = Vec::new();
        for row in rows {
            // under the lock again: an option that was set in the meantime is kept
            if row.is_set(host)? {
                continue;
            }
            job.step(&format!("set {}", row.key), None)?;
            let written = if row.in_machine {
                host.machine().set_value(&row.key, &row.value, TAG)
            } else {
                host.parts().write_setting(&row.key, &row.value)
            };
            if written.is_err() {
                return Err(failed(&row.key, &done));
            }
            done.push(row.key);
        }
        Ok(())
    }
}

/// The refusal of a write that failed: which option, and which were set before it.
fn failed(key: &str, done: &[String]) -> Error {
    let before = if done.is_empty() {
        "nothing was set before it".to_string()
    } else {
        format!("set before it: {}", done.join(", "))
    };
    PresetRefusal::ApplyFailed.refused(format!(
        "the preset could not be applied: {key} could not be written ({before})"
    ))
}

#[cfg(test)]
mod tests;

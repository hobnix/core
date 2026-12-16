//! `config set`: changes one option of machine.toml (`hs sys config plan|start set <key> <value>`, scripts/config-change.sh). It takes effect
//! with the next `hs rebuild`; the plan says so. The file is changed under its lock, the old file is kept as `machine.toml.before-config`,
//! `hs config check` runs on the result and the old file is put back when it reports a problem.
//!
//! A runtime setting (an option whose store is `settings`) is a file of its own in the state folder: it is written at once, needs no rebuild,
//! and neither the copy nor the check of machine.toml take part.

use super::extra::{ExtraLine, extra};
use super::prepare::prepare;
use super::refusal::{ConfigRefusal, refuse};
use crate::Result;
use crate::locks::ConfigFile;
use crate::ops::effect::{NOW, rebuild_sentence};
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use serde::{Deserialize, Serialize};

/// The operation `config set`.
pub(crate) struct ConfigSet;

/// The option, the new value (empty switches the option off) and, for the network card, its name typed again.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetInput {
    /// The name of the option.
    pub(crate) key: String,
    /// The new value; empty switches the option off again, so that the default applies.
    pub(crate) value: String,
    /// The name that has to be typed for the network card.
    #[serde(default)]
    pub(crate) confirm: Option<String>,
}

/// What the plan saw: that the option is in the file, its value, and the lines it added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SetFacts {
    /// Whether the option is a runtime setting (a file of its own) and not a line of machine.toml.
    pub(crate) is_setting: bool,
    /// Whether machine.toml has the option, or the file of the setting is there.
    pub(crate) is_set: bool,
    /// Its value as `machine_get` prints it (a list on one line).
    pub(crate) old: String,
    /// The warnings, dangers and notes of the plan, in their order.
    pub(crate) lines: Vec<ExtraLine>,
}

const CHECK_STEP: &str =
    "check machine.toml afterwards and put the old file back if the check fails";
const COPY_NOTE: &str = "The old file is kept as machine.toml.before-config.";

impl Change for ConfigSet {
    type Input = SetInput;
    type Facts = SetFacts;
    const DECLARATION: Declaration = Declaration {
        name: "config set",
        summary: "Change one option of machine.toml",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    /// A quick change of machine.toml. The network card is red: a wrong one takes the server off the network at the next rebuild, so it
    /// asks for the name of the card. The old file is kept, and a person looks at it before starting the change again.
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Inline,
        danger: Danger::Destructive,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 60 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "compare machine.toml with machine.toml.before-config in the state folder",
        },
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "key",
            kind: FieldKind::Text,
            help: "The option of machine.toml",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "value",
            kind: FieldKind::Text,
            help: "The new value; empty switches the option off",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "confirm",
            kind: FieldKind::Text,
            help: "The name of the network card, typed again, for nic",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(_input: &SetInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Config(ConfigFile::MachineToml),
            access: Access::Changes,
        }]
    }

    fn plan(input: &SetInput, host: &Host) -> Result<Plan<SetFacts>> {
        let prepared = prepare(&input.key, &input.value, host)?;
        let (key, value) = (input.key.as_str(), input.value.as_str());
        let lines = extra(key, value, host)?;
        let confirm = lines
            .iter()
            .find(|line| line.kind == "confirm_name")
            .map(|line| line.text.clone());
        let step = prepared.step(key, value, host)?;
        let (steps, notes) = if prepared.is_setting {
            (vec![step], vec![NOW.to_string()])
        } else {
            (
                vec![step, CHECK_STEP.to_string()],
                vec![
                    rebuild_sentence(host.machine().rebuild_seconds()?.as_deref()),
                    COPY_NOTE.to_string(),
                ],
            )
        };
        Ok(Plan {
            steps,
            notes,
            confirm,
            facts: SetFacts {
                is_setting: prepared.is_setting,
                is_set: prepared.is_set,
                old: prepared.old,
                lines,
            },
        })
    }

    fn apply(input: &SetInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let (key, value) = (input.key.as_str(), input.value.as_str());
        if key == "nic" && input.confirm.as_deref() != Some(value) {
            return Err(refuse(
                ConfigRefusal::ConfirmMissing,
                format!("type the name of the network card to confirm: {value}"),
            ));
        }
        let prepared = prepare(&input.key, &input.value, host)?;
        if prepared.is_setting {
            job.step("write the setting", None)?;
            if prepared.checked.is_off {
                host.parts().remove_setting(key)?;
            } else {
                host.parts().write_setting(key, value)?;
            }
            return Ok(());
        }
        let machine = host.machine();
        let Some(before) = machine.current_text()? else {
            return Err(refuse(
                ConfigRefusal::NoMachineToml,
                "There is no machine.toml on this server.",
            ));
        };
        job.step("change machine.toml", None)?;
        let written = if prepared.checked.is_off {
            machine.unset_value(key, "config")
        } else {
            machine.set_value(key, &prepared.checked.toml, "config")
        };
        if written.is_err() {
            return Err(refuse(
                ConfigRefusal::WriteFailed,
                "machine.toml was not changed.",
            ));
        }
        job.step("check machine.toml", None)?;
        let (code, _) = host
            .scripts()
            .sys_read(&["config".to_string(), "check".to_string()], "");
        if code != 0 {
            machine.put_back(&before)?;
            return Err(refuse(
                ConfigRefusal::CheckFailed,
                "machine.toml would have problems after that change (hs config check); it was put back.",
            ));
        }
        Ok(())
    }
}

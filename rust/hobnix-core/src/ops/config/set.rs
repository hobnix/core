//! `config set`: changes one option of machine.toml (`hs sys config plan|start set <key> <value>`, scripts/config-change.sh). It takes effect
//! with the next `hs rebuild`; the plan says so. The file is changed under its lock, the old file is kept as `machine.toml.before-config`,
//! `hs config check` runs on the result and the old file is put back when it reports a problem.
//!
//! A runtime setting (an option whose store is `settings`) is a file of its own in the state folder and no change of machine.toml: this
//! operation refuses it as [`ConfigRefusal::SettingsStore`] and the front hands it to the script, which still does those.

use super::check::{Checked, checked};
use super::extra::{ExtraLine, extra};
use super::refusal::{ConfigRefusal, refuse};
use super::{ListedOption, all_options, kind, machine_lines, machine_values};
use crate::Result;
use crate::locks::ConfigFile;
use crate::ops::effect::rebuild_sentence;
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
    /// Whether machine.toml has the option.
    pub(crate) is_set: bool,
    /// Its value as `machine_get` prints it (a list on one line).
    pub(crate) old: String,
    /// The warnings, dangers and notes of the plan, in their order.
    pub(crate) lines: Vec<ExtraLine>,
}

const CHECK_STEP: &str =
    "check machine.toml afterwards and put the old file back if the check fails";
const COPY_NOTE: &str = "The old file is kept as machine.toml.before-config.";

/// The option, found among those of the schema and of the installed packages that the interface may change.
fn find(key: &str, host: &Host) -> Result<ListedOption> {
    let option = all_options(host)?
        .into_iter()
        .find(|option| option.key == key)
        .filter(|option| option.settable);
    let Some(option) = option else {
        return Err(refuse(
            ConfigRefusal::NotSettable,
            format!(
                "'{key}' can not be changed from the interface (edit machine.toml on the server)."
            ),
        ));
    };
    if option.store == "settings" {
        return Err(refuse(
            ConfigRefusal::SettingsStore,
            format!("'{key}' is a runtime setting."),
        ));
    }
    Ok(option)
}

/// What `check_key` reads of the file: whether it has the option and the value as `machine_get` prints it, a list on one line.
fn current(option: &ListedOption, text: &str) -> (bool, String) {
    let lines = machine_lines(text, &option.key);
    let is_set = lines.is_some();
    let old = lines.unwrap_or_default();
    if kind(&option.example) == "list" {
        return (
            is_set,
            old.replace('\n', " ").trim_end_matches(' ').to_string(),
        );
    }
    (is_set, old)
}

/// Everything the plan and the apply both need: the option, the checked value and the state of the file.
struct Prepared {
    checked: Checked,
    is_set: bool,
    old: String,
}

fn prepare(input: &SetInput, host: &Host) -> Result<Prepared> {
    let key = input.key.as_str();
    let option = find(key, host)?;
    let Some(text) = host.machine().current_text()? else {
        return Err(refuse(
            ConfigRefusal::NoMachineToml,
            "There is no machine.toml on this server.",
        ));
    };
    // the listing of the options fails on a file that does not parse, so the script finds no option
    if machine_values(Some(&text)).is_err() {
        return Err(refuse(
            ConfigRefusal::KeyUnknown,
            format!("'{key}' is not an option of machine.toml.example."),
        ));
    }
    let value = checked(&option, key, &input.value)?;
    let (is_set, old) = current(&option, &text);
    if value.is_off {
        if !is_set {
            return Err(refuse(
                ConfigRefusal::NotSet,
                format!("'{key}' is not set already."),
            ));
        }
    } else {
        // a list is compared as the words of its numbers: `[100, 199]` is `100 199`
        let wanted = if kind(&option.example) == "list" {
            value.toml.replace(['[', ']', ','], "")
        } else {
            input.value.clone()
        };
        if is_set && old == wanted {
            return Err(refuse(
                ConfigRefusal::Unchanged,
                format!("'{key}' is {} already.", input.value),
            ));
        }
    }
    Ok(Prepared {
        checked: value,
        is_set,
        old,
    })
}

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
        let prepared = prepare(input, host)?;
        let (key, value) = (input.key.as_str(), input.value.as_str());
        let lines = extra(key, value, host)?;
        let step = if prepared.checked.is_off {
            let was = if prepared.old.is_empty() {
                "set"
            } else {
                &prepared.old
            };
            format!("comment {key} out in machine.toml (it was {was}); the default applies again")
        } else if prepared.is_set {
            format!(
                "change {key} in machine.toml from {} to {value}",
                prepared.old
            )
        } else {
            format!("switch {key} on in machine.toml with the value {value}")
        };
        let confirm = lines
            .iter()
            .find(|line| line.kind == "confirm_name")
            .map(|line| line.text.clone());
        Ok(Plan {
            steps: vec![step, CHECK_STEP.to_string()],
            notes: vec![
                rebuild_sentence(host.machine().rebuild_seconds()?.as_deref()),
                COPY_NOTE.to_string(),
            ],
            confirm,
            facts: SetFacts {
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
        let prepared = prepare(input, host)?;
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

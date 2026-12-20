//! `config apply`: changes several options in one plan and one start (`hs sys config plan|start apply --set key=value ...`, the guided setup,
//! scripts/config-change.sh). Every option passes the checks of `config set` and nothing is written before all pass; the options of machine.toml
//! are written together, and put back together when the check of the file fails; then the runtime settings are written.

use super::extra::{ExtraLine, extra};
use super::prepare::{Prepared, prepare};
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

/// The operation `config apply`.
pub(crate) struct ConfigApply;

/// What stands between two pairs: the record separator of ASCII. A value with a line end stays one value and is refused as the script refuses it.
pub const SEPARATOR: char = '\u{1e}';

/// The options and their values, `key=value` separated by [`SEPARATOR`] (a control character, which no value may hold), and for the
/// network card its name typed again.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApplyInput {
    /// `key=value`, each ended by the record separator; an empty value switches the option off.
    pub(crate) pairs: String,
    /// The name that has to be typed for the network card.
    #[serde(default)]
    pub(crate) confirm: Option<String>,
}

/// What the plan saw of one option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ItemFacts {
    /// The option.
    pub(crate) key: String,
    /// A runtime setting and not a line of machine.toml.
    pub(crate) is_setting: bool,
    /// Whether it is set now.
    pub(crate) is_set: bool,
    /// Its value now.
    pub(crate) old: String,
}

/// What the plan saw: each option as it is, and the lines of all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ApplyFacts {
    /// The options, in the order they were given.
    pub(crate) items: Vec<ItemFacts>,
    /// The warnings, dangers and notes of the options, in their order.
    pub(crate) lines: Vec<ExtraLine>,
}

/// One option of the call, checked.
struct Item {
    key: String,
    value: String,
    prepared: Prepared,
}

const COPY_NOTE: &str = "The old file is kept as machine.toml.before-config.";

/// The pairs as the script reads them, each checked right after it is read, so that the first problem found is the script's.
fn items(input: &ApplyInput, host: &Host) -> Result<Vec<Item>> {
    if input.pairs.is_empty() {
        return Err(refuse(
            ConfigRefusal::ArgsInvalid,
            "apply needs at least one --set key=value",
        ));
    }
    let mut items: Vec<Item> = Vec::new();
    for pair in input.pairs.split(SEPARATOR) {
        let Some((key, value)) = pair.split_once('=') else {
            return Err(refuse(
                ConfigRefusal::ArgsInvalid,
                format!("'{pair}' is not key=value."),
            ));
        };
        if items.iter().any(|item| item.key == key) {
            return Err(refuse(
                ConfigRefusal::KeyTwice,
                format!("'{key}' is given twice."),
            ));
        }
        let prepared = prepare(key, value, host)?;
        items.push(Item {
            key: key.to_string(),
            value: value.to_string(),
            prepared,
        });
    }
    Ok(items)
}

/// The lines of every option, in the order of the options.
fn all_lines(items: &[Item], host: &Host) -> Result<Vec<ExtraLine>> {
    let mut lines = Vec::new();
    for item in items {
        lines.extend(extra(&item.key, &item.value, host)?);
    }
    Ok(lines)
}

impl Change for ConfigApply {
    type Input = ApplyInput;
    type Facts = ApplyFacts;
    const DECLARATION: Declaration = Declaration {
        name: "config apply",
        summary: "Change several options of machine.toml in one step",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    /// As `config set`: the network card is red, and the old file is kept.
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
            name: "pairs",
            kind: FieldKind::Text,
            help: "The options and their values, key=value, separated by the record separator (U+001E)",
            is_required: true,
            is_positional: false,
        },
        Field {
            name: "confirm",
            kind: FieldKind::Text,
            help: "The name of the network card, typed again, for nic",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(_input: &ApplyInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Config(ConfigFile::MachineToml),
            access: Access::Changes,
        }]
    }

    fn plan(input: &ApplyInput, host: &Host) -> Result<Plan<ApplyFacts>> {
        let items = items(input, host)?;
        let lines = all_lines(&items, host)?;
        let mut steps = Vec::new();
        for item in &items {
            steps.push(item.prepared.step(&item.key, &item.value, host)?);
        }
        let machine_count = items
            .iter()
            .filter(|item| !item.prepared.is_setting)
            .count();
        let notes = if machine_count > 0 {
            vec![
                rebuild_sentence(host.machine().rebuild_seconds()?.as_deref()),
                COPY_NOTE.to_string(),
            ]
        } else {
            vec![NOW.to_string()]
        };
        let confirm = lines
            .iter()
            .find(|line| line.kind == "confirm_name")
            .map(|line| line.text.clone());
        Ok(Plan {
            steps,
            notes,
            confirm,
            facts: ApplyFacts {
                items: items
                    .iter()
                    .map(|item| ItemFacts {
                        key: item.key.clone(),
                        is_setting: item.prepared.is_setting,
                        is_set: item.prepared.is_set,
                        old: item.prepared.old.clone(),
                    })
                    .collect(),
                lines,
            },
        })
    }

    fn apply(input: &ApplyInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let items = items(input, host)?;
        for item in items.iter().filter(|item| item.key == "nic") {
            if input.confirm.as_deref() != Some(item.value.as_str()) {
                return Err(refuse(
                    ConfigRefusal::ConfirmMissing,
                    format!(
                        "type the name of the network card to confirm: {}",
                        item.value
                    ),
                ));
            }
        }
        let machine = host.machine();
        let Some(keep) = machine.current_text()? else {
            return Err(refuse(
                ConfigRefusal::NoMachineToml,
                "There is no machine.toml on this server.",
            ));
        };
        let has_machine = items.iter().any(|item| !item.prepared.is_setting);
        if has_machine {
            job.step("change machine.toml", None)?;
            write_machine(&items, &keep, host)?;
        }
        write_settings(&items, has_machine, &keep, host)
    }
}

/// The options of machine.toml, one after the other; the first that fails puts the file back. Then the check; a problem puts it back too.
fn write_machine(items: &[Item], keep: &str, host: &Host) -> Result<()> {
    let machine = host.machine();
    let mut done = String::new();
    for item in items.iter().filter(|item| !item.prepared.is_setting) {
        let written = if item.prepared.checked.is_off {
            machine.unset_value(&item.key, "config")
        } else {
            machine.set_value(&item.key, &item.prepared.checked.toml, "config")
        };
        if written.is_err() {
            machine.put_back(keep)?;
            let put_back = if done.is_empty() {
                String::new()
            } else {
                format!("; written and put back:{done}")
            };
            return Err(refuse(
                ConfigRefusal::WriteFailed,
                format!(
                    "machine.toml was not changed ({} failed{put_back}); no setting was written.",
                    item.key
                ),
            ));
        }
        done.push(' ');
        done.push_str(&item.key);
    }
    let (code, _) = host
        .scripts()
        .sys_read(&["config".to_string(), "check".to_string()], "");
    if code != 0 {
        machine.put_back(keep)?;
        return Err(refuse(
            ConfigRefusal::CheckFailed,
            "machine.toml would have problems after these changes (hs config check); it was put back, no setting was written.",
        ));
    }
    // each single change kept the file as it was before its option; the plan promises the file as it was before all of them
    machine.keep_copy("config", keep)?;
    Ok(())
}

/// The runtime settings, in order; one that fails puts machine.toml back, and the ones before it stay.
fn write_settings(items: &[Item], has_machine: bool, keep: &str, host: &Host) -> Result<()> {
    let mut written = String::new();
    for item in items.iter().filter(|item| item.prepared.is_setting) {
        let result = if item.prepared.checked.is_off {
            host.parts().remove_setting(&item.key)
        } else {
            host.parts().write_setting(&item.key, &item.value)
        };
        if result.is_err() {
            if has_machine {
                host.machine().put_back(keep)?;
            }
            let already = if written.is_empty() {
                String::new()
            } else {
                format!("; already written:{written}")
            };
            let back = if has_machine {
                "; machine.toml was put back"
            } else {
                ""
            };
            return Err(refuse(
                ConfigRefusal::WriteFailed,
                format!("{} could not be written{already}{back}.", item.key),
            ));
        }
        written.push(' ');
        written.push_str(&item.key);
    }
    Ok(())
}

//! `parts switch`: puts a part of the core into the list `capabilities` of machine.toml or takes it out (`hs sys parts plan|start
//! enable|disable <part>`, scripts/part-change.sh). It takes effect with the next `hs rebuild`; the plan says so. An extension is switched
//! by `hs ext`, which starts programs: it is not a change of a file, so this operation refuses it and the front hands it to the script.

use super::list::{PartKind, PartRow, part_rows};
use super::{CAPABILITIES, capability_lines, is_part_name};
use crate::locks::ConfigFile;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::error::Error as StdError;
use std::fmt;

/// The operation `parts switch`.
pub(crate) struct PartsSwitch;

/// What to do with the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchAction {
    /// Put it into the list.
    Enable,
    /// Take it out of the list.
    Disable,
}

impl SwitchAction {
    /// `enable` or `disable`; None for any other word.
    pub fn parse(word: &str) -> Option<SwitchAction> {
        match word {
            "enable" => Some(SwitchAction::Enable),
            "disable" => Some(SwitchAction::Disable),
            _ => None,
        }
    }

    /// The word.
    pub fn word(self) -> &'static str {
        match self {
            SwitchAction::Enable => "enable",
            SwitchAction::Disable => "disable",
        }
    }
}

/// The part and what to do with it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SwitchInput {
    /// `enable` or `disable`.
    pub(crate) action: String,
    /// The name of the part.
    pub(crate) part: String,
}

/// What the plan saw and the apply needs to find the same: the state of the part and the list it will write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SwitchFacts {
    /// Whether the part is on now.
    pub(crate) is_on: bool,
    /// Switched on in machine.toml, but not built yet.
    pub(crate) is_pending: bool,
    /// Whether it brings a NixOS module, so that the change needs a rebuild.
    pub(crate) brings_module: bool,
    /// The list `capabilities` as the file has it now.
    pub(crate) capabilities: Vec<String>,
}

/// Why a switch is refused; the cause of the `Refused` error, so that a front gives the code of the catalogue without reading the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchRefusal {
    /// The action is neither `enable` nor `disable` (`action.unknown`).
    BadAction,
    /// The name is not the name of a part (`name.invalid`).
    BadName,
    /// No part of that name (`part.unknown`).
    Unknown,
    /// The part follows the role of the server (`part.not-switchable`).
    NotSwitchable,
    /// An extension, which `hs ext` switches.
    Extension,
    /// Switched on already, waits for the rebuild (`part.pending`).
    Pending,
    /// Already in the state asked for (`part.already`).
    Already,
}

impl fmt::Display for SwitchRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SwitchRefusal::BadAction => "not enable or disable",
            SwitchRefusal::BadName => "not a part name",
            SwitchRefusal::Unknown => "no such part",
            SwitchRefusal::NotSwitchable => "not switched by hand",
            SwitchRefusal::Extension => "an extension, switched by hs ext",
            SwitchRefusal::Pending => "switched on, waits for the rebuild",
            SwitchRefusal::Already => "already in that state",
        })
    }
}

impl StdError for SwitchRefusal {}

impl SwitchRefusal {
    /// The refusal of `error`, when it is one of these.
    pub fn of(error: &Error) -> Option<SwitchRefusal> {
        StdError::source(error)?
            .downcast_ref::<SwitchRefusal>()
            .copied()
    }
}

fn refuse(reason: SwitchRefusal, text: String) -> Error {
    Error::refused(text).because(reason)
}

/// `This takes effect at once; no rebuild is needed.` (`effect_now`).
const NOW: &str = "This takes effect at once; no rebuild is needed.";

/// `effect_rebuild` of scripts/lib/effect.sh: the sentence and how long the last rebuild took, when a rebuild was timed.
fn rebuild_sentence(seconds: Option<&str>) -> String {
    let took = seconds
        .map(|text| text.trim_end_matches('\n'))
        .filter(|text| !text.is_empty() && text.chars().all(|digit| digit.is_ascii_digit()))
        .and_then(|text| text.parse::<u64>().ok())
        .map_or_else(
            || {
                " A rebuild takes several minutes; none has been timed on this server yet."
                    .to_string()
            },
            |seconds| {
                format!(
                    " The last rebuild took about {} min.",
                    seconds.saturating_add(59) / 60
                )
            },
        );
    format!("This takes effect with hs rebuild.{took}")
}

fn capabilities_of(host: &Host) -> Result<Vec<String>> {
    Ok(capability_lines(host.machine().current_text()?.as_deref()))
}

/// `enable` or `disable`, refused as part-change.sh refuses another word.
fn action_of(input: &SwitchInput) -> Result<SwitchAction> {
    SwitchAction::parse(&input.action).ok_or_else(|| {
        refuse(
            SwitchRefusal::BadAction,
            "unknown action (enable or disable)".to_string(),
        )
    })
}

/// The part and its row, refused as part-change.sh refuses.
fn row_of(input: &SwitchInput, host: &Host) -> Result<PartRow> {
    let name = &input.part;
    if !is_part_name(name) {
        return Err(refuse(
            SwitchRefusal::BadName,
            "not a part name".to_string(),
        ));
    }
    let Some(row) = part_rows(host)?.remove(name) else {
        return Err(refuse(
            SwitchRefusal::Unknown,
            format!("There is no part called {name}."),
        ));
    };
    if !row.is_switchable {
        return Err(refuse(
            SwitchRefusal::NotSwitchable,
            format!("{name} follows the role of this server; it is not switched here."),
        ));
    }
    if row.kind == PartKind::Extension {
        return Err(refuse(
            SwitchRefusal::Extension,
            format!("{name} is an extension: hs ext switches it."),
        ));
    }
    Ok(row)
}

/// `"a", "b"` quoted as TOML texts, in the brackets of a list.
fn list_value(names: &[String]) -> Result<String> {
    let quoted: std::result::Result<Vec<String>, serde_json::Error> =
        names.iter().map(serde_json::to_string).collect();
    let quoted = quoted.map_err(|error| Error::failed(error.to_string()))?;
    Ok(format!("[{}]", quoted.join(", ")))
}

impl Change for PartsSwitch {
    type Input = SwitchInput;
    type Facts = SwitchFacts;
    const DECLARATION: Declaration = Declaration {
        name: "parts switch",
        summary: "Switch an optional part on or off",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    /// A quick change of machine.toml. Switching a part with a module off stops its services at the next rebuild, so it is red and asks for
    /// the name; nothing is lost until then and a person looks at the list before starting it again.
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Inline,
        danger: Danger::Destructive,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 10 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "look at the list capabilities in machine.toml",
        },
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "action",
            kind: FieldKind::Text,
            help: "enable or disable",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "part",
            kind: FieldKind::Text,
            help: "The part to switch",
            is_required: true,
            is_positional: true,
        },
    ];

    fn targets(_input: &SwitchInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Config(ConfigFile::MachineToml),
            access: Access::Changes,
        }]
    }

    fn plan(input: &SwitchInput, host: &Host) -> Result<Plan<SwitchFacts>> {
        let enable = action_of(input)? == SwitchAction::Enable;
        let row = row_of(input, host)?;
        let name = &input.part;
        let capabilities = capabilities_of(host)?;
        let is_pending = !row.is_on && row.brings_module && capabilities.contains(name);
        if enable && is_pending {
            return Err(refuse(
                SwitchRefusal::Pending,
                format!("{name} is switched on already; it takes effect with the next hs rebuild."),
            ));
        }
        if enable && row.is_on {
            return Err(refuse(
                SwitchRefusal::Already,
                format!("{name} is on already."),
            ));
        }
        if !enable && !row.is_on && !is_pending {
            return Err(refuse(
                SwitchRefusal::Already,
                format!("{name} is off already."),
            ));
        }
        let step = if enable {
            format!("put {name} into the list capabilities of machine.toml")
        } else {
            format!("take {name} out of the list capabilities of machine.toml")
        };
        let rebuild = rebuild_sentence(host.machine().rebuild_seconds()?.as_deref());
        let (notes, confirm) = if is_pending {
            (
                vec!["It was not built yet: nothing stops.".to_string(), rebuild],
                None,
            )
        } else if row.brings_module {
            (vec![rebuild], (!enable).then(|| name.clone()))
        } else {
            (
                vec![format!(
                    "{NOW} The pages and commands of {name} appear or go away at once."
                )],
                None,
            )
        };
        Ok(Plan {
            steps: vec![step],
            notes,
            confirm,
            facts: SwitchFacts {
                is_on: row.is_on,
                is_pending,
                brings_module: row.brings_module,
                capabilities,
            },
        })
    }

    fn apply(input: &SwitchInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step("change the list capabilities of machine.toml", None)?;
        let mut names: Vec<String> = capabilities_of(host)?
            .into_iter()
            .filter(|listed| *listed != input.part)
            .collect();
        if action_of(input)? == SwitchAction::Enable {
            names.push(input.part.clone());
        }
        // the copy `hs ext` made for this list stays `before-ext`
        host.machine()
            .set_value(CAPABILITIES, &list_value(&names)?, "ext")?;
        Ok(())
    }
}

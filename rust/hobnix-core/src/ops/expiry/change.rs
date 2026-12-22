//! `expiry add` and `expiry remove`: write an entry of the list of expiry dates down, or take it off. The plan has the lines of
//! `hs sys expiry plan add|remove` (scripts/expiry-change.sh), the start writes the list as scripts/expiry.sh does. Both are quick changes
//! of one text file and run in the process of their caller (ADR 0046 C5).
//!
//! There is no lock: the script takes none, and a byte-for-byte port keeps it so (decision of the orchestrator, ADR 0035). Two writers at the
//! same moment can lose one entry; the lock is an item of 0.16 (#1775).

use super::{day_number, entries};
use crate::ops::{
    AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration, Field,
    FieldKind, JobContext, Plan, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fmt;

#[cfg(test)]
mod tests;

/// The reasons a change of the list is refused, with the codes of scripts/lib/error-codes.tsv and the texts of scripts/expiry-change.sh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpiryRefusal {
    /// The action is neither `add` nor `remove`.
    ActionUnknown,
    /// No name was given.
    NameMissing,
    /// The name is not of the allowed shape.
    NameInvalid,
    /// An option has no value.
    ValueMissing(&'static str),
    /// An option the command does not know.
    OptionUnknown(String),
    /// The date is not a date of the calendar in the form `YYYY-MM-DD`.
    DateInvalid(String),
    /// The hint is not one line of at most 120 characters.
    RenewInvalid,
    /// More arguments than `remove` takes.
    ArgsUnexpected,
    /// No entry has the name.
    Unknown(String),
}

impl ExpiryRefusal {
    /// The code of the catalogue.
    pub fn code(&self) -> &'static str {
        match self {
            ExpiryRefusal::ActionUnknown => "action.unknown",
            ExpiryRefusal::NameMissing => "expiry.name-missing",
            ExpiryRefusal::NameInvalid => "name.invalid",
            ExpiryRefusal::ValueMissing(_) => "expiry.value-missing",
            ExpiryRefusal::OptionUnknown(_) => "option.unknown",
            ExpiryRefusal::DateInvalid(_) => "expiry.date-invalid",
            ExpiryRefusal::RenewInvalid => "expiry.renew-invalid",
            ExpiryRefusal::ArgsUnexpected => "args.unexpected",
            ExpiryRefusal::Unknown(_) => "expiry.unknown",
        }
    }

    /// The reason a person reads.
    pub fn reason(&self) -> String {
        match self {
            ExpiryRefusal::ActionUnknown => "unknown action (add or remove)".to_string(),
            ExpiryRefusal::NameMissing => "a name is needed".to_string(),
            ExpiryRefusal::NameInvalid => {
                "invalid name (letters, digits, spaces and . _ ( ) -)".to_string()
            }
            ExpiryRefusal::ValueMissing(option) => format!("{option} needs a value"),
            ExpiryRefusal::OptionUnknown(option) => format!("unknown option {option}"),
            ExpiryRefusal::DateInvalid(date) => {
                format!("'{date}' is not a date. Use YYYY-MM-DD.")
            }
            ExpiryRefusal::RenewInvalid => {
                "the renewal hint is one line of at most 120 characters".to_string()
            }
            ExpiryRefusal::ArgsUnexpected => "unexpected extra arguments".to_string(),
            ExpiryRefusal::Unknown(name) => format!("There is no entry called '{name}'."),
        }
    }

    /// The refusal as an error that carries `self` as its source, so a front end can read the code.
    pub fn refused(self) -> Error {
        Error::refused(self.reason()).because(self)
    }
}

impl fmt::Display for ExpiryRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason())
    }
}

impl std::error::Error for ExpiryRefusal {}

/// `^[A-Za-z0-9][A-Za-z0-9\ ._()-]{0,60}$`.
///
/// # Errors
/// `NameInvalid` when the name has another shape.
pub fn check_name(name: &str) -> std::result::Result<(), ExpiryRefusal> {
    let mut characters = name.chars();
    let shaped = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name.chars().count() <= 61
        && characters
            .all(|character| character.is_ascii_alphanumeric() || " ._()-".contains(character));
    if shaped {
        Ok(())
    } else {
        Err(ExpiryRefusal::NameInvalid)
    }
}

/// `^[0-9]{4}-[0-9]{2}-[0-9]{2}$` and a date `date -u -d` takes.
///
/// # Errors
/// `DateInvalid` when it is no date of the calendar in that form.
pub fn check_date(date: &str) -> std::result::Result<(), ExpiryRefusal> {
    if day_number(date).is_some() {
        Ok(())
    } else {
        Err(ExpiryRefusal::DateInvalid(date.to_string()))
    }
}

/// No tab or line break and at most 120 characters.
///
/// # Errors
/// `RenewInvalid` when the hint is longer or has a line break.
pub fn check_renew(renew: &str) -> std::result::Result<(), ExpiryRefusal> {
    if renew.contains(['\t', '\n']) || renew.chars().count() > 120 {
        Err(ExpiryRefusal::RenewInvalid)
    } else {
        Ok(())
    }
}

/// The quick change of a text file that runs in the process of its caller (ADR 0046 C5).
const LIST_CHANGE: ChangeDeclaration = ChangeDeclaration {
    run: RunMode::Inline,
    danger: Danger::Normal,
    cancel: CancelClass::Never,
    push_on_success: false,
    time_rule: TimeRule::Limit { seconds: 60 },
    after_interrupt: AfterInterrupt::SafeToRepeat,
};

/// What the plan found: the lines it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ListFacts {
    /// The heading of the plan.
    pub heading: String,
    /// The warning that the entry is on the list already; empty when it is not.
    pub warn: String,
    /// The command line of the script, as the plan names it.
    pub command: String,
}

/// Whether an entry of this name is on the list (`expiry.sh --list`).
fn is_listed(host: &Host, name: &str) -> Result<bool> {
    let text = host.expiry().list_text()?.unwrap_or_default();
    Ok(entries(&text).any(|entry| entry.name == name))
}

/// The operation `expiry add`.
pub(crate) struct ExpiryAdd;

/// What to write down.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AddInput {
    /// What runs out.
    pub(crate) name: String,
    /// When: `YYYY-MM-DD`.
    pub(crate) date: String,
    /// How it is renewed; empty for no hint.
    #[serde(default)]
    pub(crate) renew: String,
}

impl Change for ExpiryAdd {
    type Input = AddInput;
    type Facts = ListFacts;
    const DECLARATION: Declaration = Declaration {
        name: "expiry add",
        summary: "Write down that something runs out on a date",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = LIST_CHANGE;
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            kind: FieldKind::Text,
            help: "What runs out (letters, digits, spaces and . _ ( ) -)",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "date",
            kind: FieldKind::Text,
            help: "The date it runs out, as YYYY-MM-DD",
            is_required: true,
            is_positional: false,
        },
        Field {
            name: "renew",
            kind: FieldKind::Text,
            help: "How it is renewed: a hint of one line",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(_input: &AddInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(_input: &AddInput) -> Option<String> {
        Some("expiry add".to_string())
    }

    fn plan(input: &AddInput, host: &Host) -> Result<Plan<ListFacts>> {
        check_name(&input.name).map_err(ExpiryRefusal::refused)?;
        check_date(&input.date).map_err(ExpiryRefusal::refused)?;
        check_renew(&input.renew).map_err(ExpiryRefusal::refused)?;
        let name = &input.name;
        let mut steps = vec![format!("write down that {name} runs out on {}", input.date)];
        if !input.renew.is_empty() {
            steps.push(format!("keep the hint: {}", input.renew));
        }
        let warn = if is_listed(host, name)? {
            format!("{name} is on the list already: its date and hint are replaced.")
        } else {
            String::new()
        };
        let mut command = format!(
            "bash {} add {name} {}",
            host.expiry().script_path()?,
            input.date
        );
        if !input.renew.is_empty() {
            command.push(' ');
            command.push_str(&input.renew);
        }
        Ok(Plan {
            steps,
            notes: vec![
                "The health check warns 30 days and 7 days before the date, and once it has passed."
                    .to_string(),
            ],
            confirm: None,
            facts: ListFacts {
                heading: format!("add {name} to the expiry dates"),
                warn,
                command,
            },
        })
    }

    fn apply(input: &AddInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step("write the entry down", None)?;
        host.expiry()
            .set_entry(&input.name, &input.date, &input.renew)?;
        Ok(())
    }
}

/// The operation `expiry remove`.
pub(crate) struct ExpiryRemove;

/// What to take off.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RemoveInput {
    /// The name of the entry.
    pub(crate) name: String,
}

impl Change for ExpiryRemove {
    type Input = RemoveInput;
    type Facts = ListFacts;
    const DECLARATION: Declaration = Declaration {
        name: "expiry remove",
        summary: "Take an entry off the list of expiry dates",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = LIST_CHANGE;
    const FIELDS: &'static [Field] = &[Field {
        name: "name",
        kind: FieldKind::Text,
        help: "The name of the entry",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &RemoveInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(_input: &RemoveInput) -> Option<String> {
        Some("expiry remove".to_string())
    }

    fn plan(input: &RemoveInput, host: &Host) -> Result<Plan<ListFacts>> {
        check_name(&input.name).map_err(ExpiryRefusal::refused)?;
        let name = &input.name;
        if !is_listed(host, name)? {
            return Err(ExpiryRefusal::Unknown(name.clone()).refused());
        }
        Ok(Plan {
            steps: vec![format!("take {name} off the list")],
            notes: vec!["The health check stops watching it. Add it again any time.".to_string()],
            confirm: None,
            facts: ListFacts {
                heading: format!("remove {name} from the expiry dates"),
                warn: String::new(),
                command: format!("bash {} remove {name}", host.expiry().script_path()?),
            },
        })
    }

    fn apply(input: &RemoveInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step("take the entry off the list", None)?;
        if host.expiry().remove_entry(&input.name)? {
            Ok(())
        } else {
            Err(ExpiryRefusal::Unknown(input.name.clone()).refused())
        }
    }
}

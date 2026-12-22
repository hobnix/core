//! Why a change of the acknowledgements is refused, with the codes of scripts/lib/error-codes.tsv and the texts of scripts/health-change.sh.

use crate::Error;
use std::fmt;

/// The reasons the plan of a change of the acknowledgements refuses, with the codes of scripts/lib/error-codes.tsv and the texts of
/// scripts/health-change.sh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthRefusal {
    /// The action is not `ack`, `unack` or `resume`.
    ActionUnknown,
    /// More words than the action takes.
    ArgsUnexpected,
    /// `resume` while nothing is paused.
    NothingPaused,
    /// No problem id was given.
    IdMissing,
    /// `--for` is not a number of at most four digits and one of `m`, `h`, `d`, `w`.
    ForInvalid,
    /// `--note` is missing or longer than 200 characters.
    NoteInvalid,
    /// The id has characters that are not allowed.
    IdInvalid,
    /// The id is not in the list of active problems.
    NotActive(String),
    /// The problem is acknowledged already.
    AckedAlready(String),
    /// The problem is not acknowledged.
    NotAcked(String),
}

impl HealthRefusal {
    /// The code of the catalogue.
    pub fn code(&self) -> &'static str {
        match self {
            HealthRefusal::ActionUnknown => "action.unknown",
            HealthRefusal::ArgsUnexpected => "args.unexpected",
            HealthRefusal::NothingPaused => "health.nothing-paused",
            HealthRefusal::IdMissing => "health.id-missing",
            HealthRefusal::ForInvalid => "health.for-invalid",
            HealthRefusal::NoteInvalid => "health.note-invalid",
            HealthRefusal::IdInvalid => "health.id-invalid",
            HealthRefusal::NotActive(_) => "health.not-active",
            HealthRefusal::AckedAlready(_) => "health.acked-already",
            HealthRefusal::NotAcked(_) => "health.not-acked",
        }
    }

    /// The reason a person reads.
    pub fn reason(&self) -> String {
        match self {
            HealthRefusal::ActionUnknown => "unknown action (ack, unack or resume)".to_string(),
            HealthRefusal::ArgsUnexpected => "unexpected extra arguments".to_string(),
            HealthRefusal::NothingPaused => "Nothing is paused.".to_string(),
            HealthRefusal::IdMissing => "a problem id is needed".to_string(),
            HealthRefusal::ForInvalid => {
                "--for needs a time such as 90m, 12h, 7d or 2w".to_string()
            }
            HealthRefusal::NoteInvalid => {
                "--note needs a text of at most 200 characters".to_string()
            }
            HealthRefusal::IdInvalid => "invalid problem id".to_string(),
            HealthRefusal::NotActive(id) => format!("{id} is not an active problem."),
            HealthRefusal::AckedAlready(id) => format!("{id} is acknowledged already."),
            HealthRefusal::NotAcked(id) => format!("{id} is not acknowledged."),
        }
    }

    /// The refusal as an error that carries `self` as its source, so a front end can read the code.
    pub fn refused(self) -> Error {
        Error::refused(self.reason()).because(self)
    }
}

impl fmt::Display for HealthRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason())
    }
}

impl std::error::Error for HealthRefusal {}

/// `^[A-Za-z0-9][A-Za-z0-9:._\ ()-]{0,100}$`.
///
/// # Errors
/// `IdInvalid` when the id has another shape.
pub fn check_id(id: &str) -> Result<(), HealthRefusal> {
    let mut characters = id.chars();
    let shaped = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && id.chars().count() <= 101
        && characters
            .all(|character| character.is_ascii_alphanumeric() || ":._ ()-".contains(character));
    if shaped {
        Ok(())
    } else {
        Err(HealthRefusal::IdInvalid)
    }
}

/// `^[0-9]{1,4}[mhdw]$`: the number and the seconds of its unit.
pub(super) fn parse_for(text: &str) -> Option<(i64, i64)> {
    let unit = text.chars().last()?;
    let digits = text.get(..text.len() - 1)?;
    let seconds = match unit {
        'm' => 60,
        'h' => 3600,
        'd' => 86_400,
        'w' => 604_800,
        _ => return None,
    };
    let valid = (1..=4).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit());
    valid
        .then(|| digits.parse().ok())
        .flatten()
        .map(|count| (count, seconds))
}

/// The `--for` time of the plan: empty for none, else as `^[0-9]{1,4}[mhdw]$`.
///
/// # Errors
/// `ForInvalid` when it has another shape.
pub fn check_for(text: &str) -> Result<(), HealthRefusal> {
    if text.is_empty() || parse_for(text).is_some() {
        Ok(())
    } else {
        Err(HealthRefusal::ForInvalid)
    }
}

/// The `--note` text: at most 200 characters.
///
/// # Errors
/// `NoteInvalid` when it is longer.
pub fn check_note(text: &str) -> Result<(), HealthRefusal> {
    if text.chars().count() <= 200 {
        Ok(())
    } else {
        Err(HealthRefusal::NoteInvalid)
    }
}

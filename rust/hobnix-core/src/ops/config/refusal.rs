//! Why `config set` refuses, as the codes of `scripts/lib/error-codes.tsv` (ADR 0028): the cause of the `Refused` error, so that a front
//! gives the code without reading the sentence.

use crate::Error;
use std::error::Error as StdError;
use std::fmt;

/// A refusal of a change of the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigRefusal {
    /// The option is not one the interface changes (`config.not-settable`).
    NotSettable,
    /// There is no machine.toml (`config.no-machine-toml`).
    NoMachineToml,
    /// The option is no option of the example (`config.key-unknown`).
    KeyUnknown,
    /// The value does not fit the option (`config.value-invalid`).
    ValueInvalid,
    /// The option is a list or a table (`config.not-scalar`).
    NotScalar,
    /// Switched off, and it is not set (`config.not-set`).
    NotSet,
    /// It has this value already (`config.unchanged`).
    Unchanged,
    /// The option cannot be switched off (`config.cannot-switch-off`).
    CannotSwitchOff,
    /// The name that has to be typed is missing (`confirm.missing`).
    ConfirmMissing,
    /// The file could not be changed (`config.write-failed`).
    WriteFailed,
    /// The change would break the file (`config.check-failed`).
    CheckFailed,
    /// Nothing is new: the file is in the layout already (`config.nothing-new`).
    NothingNew,
    /// The file could not be written in the layout of the example (`config.rewrite-failed`).
    RewriteFailed,
    /// The arguments are not keys and values (`config.args-invalid`).
    ArgsInvalid,
    /// An option was given twice (`config.key-twice`).
    KeyTwice,
}

impl ConfigRefusal {
    /// The code of the catalogue.
    pub fn code(self) -> &'static str {
        match self {
            ConfigRefusal::NotSettable => "config.not-settable",
            ConfigRefusal::NoMachineToml => "config.no-machine-toml",
            ConfigRefusal::KeyUnknown => "config.key-unknown",
            ConfigRefusal::ValueInvalid => "config.value-invalid",
            ConfigRefusal::NotScalar => "config.not-scalar",
            ConfigRefusal::NotSet => "config.not-set",
            ConfigRefusal::Unchanged => "config.unchanged",
            ConfigRefusal::CannotSwitchOff => "config.cannot-switch-off",
            ConfigRefusal::ConfirmMissing => "confirm.missing",
            ConfigRefusal::WriteFailed => "config.write-failed",
            ConfigRefusal::CheckFailed => "config.check-failed",
            ConfigRefusal::NothingNew => "config.nothing-new",
            ConfigRefusal::RewriteFailed => "config.rewrite-failed",
            ConfigRefusal::ArgsInvalid => "config.args-invalid",
            ConfigRefusal::KeyTwice => "config.key-twice",
        }
    }

    /// The refusal of `error`, when it is one of these.
    pub fn of(error: &Error) -> Option<ConfigRefusal> {
        StdError::source(error)?
            .downcast_ref::<ConfigRefusal>()
            .copied()
    }
}

impl fmt::Display for ConfigRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl StdError for ConfigRefusal {}

/// A `Refused` error with this reason and sentence.
pub(super) fn refuse(reason: ConfigRefusal, text: impl Into<String>) -> Error {
    Error::refused(text).because(reason)
}

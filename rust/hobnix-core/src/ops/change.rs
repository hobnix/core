//! What a change is (ADR 0036 OP1, OP3, OP7, OP11): a plan that only reads, and an apply that runs inside a job.

use super::{Declaration, Field, Target};
use crate::system::Host;
use crate::{Result, Secret};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fmt;

/// How much a change can destroy (OP3, OP8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Danger {
    /// Nothing is lost that cannot be made again.
    Normal,
    /// Data can be lost: a person types the name of what changes.
    Destructive,
}

impl Danger {
    /// The word of OP3.
    pub fn word(self) -> &'static str {
        match self {
            Danger::Normal => "normal",
            Danger::Destructive => "destructive",
        }
    }
}

/// Whether a running step may be stopped (OP3, OP11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelClass {
    /// The step may be stopped at once.
    Now,
    /// The step stops at its next safe point.
    AtSafePoint,
    /// The step runs to its end.
    Never,
}

impl CancelClass {
    /// The word of OP3.
    pub fn word(self) -> &'static str {
        match self {
            CancelClass::Now => "now",
            CancelClass::AtSafePoint => "at-safe-point",
            CancelClass::Never => "never",
        }
    }
}

/// How long a job may take (OP3; JR21: a quiet time alone never kills storage work, which the runner enforces later).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeRule {
    /// The whole job ends after this many seconds.
    Limit {
        /// The seconds the job may take.
        seconds: u32,
    },
    /// Work that reports progress: the longest time without a report, in seconds.
    LongestQuiet {
        /// The seconds between two reports.
        seconds: u32,
    },
}

/// What a person may do after the job was interrupted (OP3, OP12). Reconcile never runs anything again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterInterrupt {
    /// Starting it again does no harm.
    SafeToRepeat,
    /// A person looks first.
    InspectFirst {
        /// One English line: what to look at before starting it again.
        how: &'static str,
    },
}

impl AfterInterrupt {
    /// The word of OP3.
    pub fn word(self) -> &'static str {
        match self {
            AfterInterrupt::SafeToRepeat => "safe-to-repeat",
            AfterInterrupt::InspectFirst { .. } => "inspect-first",
        }
    }
}

/// How a change runs (ADR 0046 C5, the exception to OP1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    /// As a core job: a record, a unit of systemd, the cancel and the push (OP1).
    Job,
    /// In the process of the caller, at once: the same plan, the same facts read again and the same locks, but no record and no unit.
    /// For a quick change of a file of settings, which answers `status done`; it may change nothing but files of settings, which the
    /// runner checks.
    Inline,
}

impl RunMode {
    /// The word of the declaration.
    pub fn word(self) -> &'static str {
        match self {
            RunMode::Job => "job",
            RunMode::Inline => "inline",
        }
    }
}

/// The facts of a change that hold for every call (OP3), beside its [`Declaration`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeDeclaration {
    /// How it runs.
    pub run: RunMode,
    /// How much it can destroy.
    pub danger: Danger,
    /// The class of every step that does not name its own.
    pub cancel: CancelClass,
    /// Whether a job that ends well sends a push (JR23: off = a quick job).
    pub push_on_success: bool,
    /// How long the job may take.
    pub time_rule: TimeRule,
    /// What a person may do after an interruption.
    pub after_interrupt: AfterInterrupt,
}

/// What a change will do, read from the system and changing nothing (OP7). Stored with the job (JR4) and compared again (OP10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan<F> {
    /// The steps in plain English, in order.
    pub steps: Vec<String>,
    /// What a person should know before the start, in plain English, such as what goes down with it; no step of the job. A plan
    /// stored without it has none.
    #[serde(default)]
    pub notes: Vec<String>,
    /// The name a person must type for a destructive change (the disk, not the pool); None when none is asked.
    pub confirm: Option<String>,
    /// The safety facts the runner reads again before apply.
    pub facts: F,
}

/// The name of a password a change needs, such as `disk-passphrase` (ADR 0038 JR16): lower-case letters, digits and `-`, 1 to 32
/// characters, which a test checks for every change of [`all`](super::all). It names the password, never holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CredentialName(pub &'static str);

impl CredentialName {
    /// The name.
    pub fn as_str(self) -> &'static str {
        self.0
    }

    /// Whether the name keeps the rule above.
    pub fn is_valid(self) -> bool {
        crate::system::is_credential_name(self.0)
    }
}

impl fmt::Display for CredentialName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// What `apply` sees of its job (OP11).
pub trait JobContext {
    /// Begins the next step; `cancel` is its class, None = the declared one.
    ///
    /// # Errors
    ///
    /// When a cancel request ends the job here (class `now`). The operation returns the error unchanged.
    fn step(&mut self, text: &str, cancel: Option<CancelClass>) -> Result<()>;

    /// A place where the job can stop cleanly.
    ///
    /// # Errors
    ///
    /// When a cancel request ends the job here (class `now` or `at-safe-point`).
    fn safe_point(&mut self) -> Result<()>;

    /// The password `name`, which systemd handed to the unit of the job (JR16); read again on each call.
    ///
    /// # Errors
    ///
    /// `Refused` for a name the change did not declare in [`Change::CREDENTIALS`]; `Failed` when the job has no such password, such
    /// as after a restart of the server (JR17).
    fn credential(&mut self, name: CredentialName) -> Result<Secret>;

    /// The held lock over all instances, for a script that shall not take it itself; None when the job does not hold it.
    fn instances_lock(&self) -> Option<&std::fs::File> {
        None
    }
}

/// An operation that changes something: always a job (OP1).
pub trait Change {
    /// A flat struct that refuses unknown fields, or [`NoInput`](super::NoInput) (OP4). It can hold no `Secret` (not `Serialize`).
    type Input: DeserializeOwned + Serialize;
    /// The safety facts of the plan (OP7).
    type Facts: DeserializeOwned + Serialize + PartialEq + fmt::Debug;
    /// The facts that hold for every call.
    const DECLARATION: Declaration;
    /// The change half of the declaration.
    const CHANGE: ChangeDeclaration;
    /// The fields of [`Change::Input`], by the same names.
    const FIELDS: &'static [Field];
    /// The passwords a job of the change is given (JR16); none by default. A start must hand over exactly these.
    const CREDENTIALS: &'static [CredentialName] = &[];

    /// The resources a call with `input` touches (OP5); locks and refresh signals come from the `changes` ones.
    fn targets(input: &Self::Input) -> Vec<Target>;

    /// The row key of a job of a call with `input` (web/src/jobkey.js, such as `ct web stop`): the record's `key`, by which the web
    /// interface shows the row as busy or failed. None by default: the record gets no key.
    fn row_key(_input: &Self::Input) -> Option<String> {
        None
    }

    /// Reads the system and changes nothing (OP7).
    ///
    /// # Errors
    ///
    /// What the reads report; `Error::Refused` when the input does not fit the system.
    fn plan(input: &Self::Input, host: &Host) -> Result<Plan<Self::Facts>>;

    /// Makes the change, inside a job, after the runner found the facts unchanged (OP10).
    ///
    /// # Errors
    ///
    /// What failed, or the error of `job` after a cancel request.
    fn apply(input: &Self::Input, job: &mut dyn JobContext, host: &Host) -> Result<()>;
}

#[cfg(test)]
pub(crate) mod tests;

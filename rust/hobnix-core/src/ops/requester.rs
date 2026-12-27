//! Who asks for an operation, and whether they may (ADR 0036 OP6). The core checks this, not the front end.

use super::declaration::{Caller, Declaration, Role};
use crate::{Error, Result};

/// The program a person uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontEnd {
    /// The command line.
    Cli,
    /// The web interface.
    Web,
}

impl From<FrontEnd> for Caller {
    fn from(front_end: FrontEnd) -> Caller {
        match front_end {
            FrontEnd::Cli => Caller::Cli,
            FrontEnd::Web => Caller::Web,
        }
    }
}

/// What made the system ask on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// A time came.
    Timer,
    /// Something happened that a hook waits for.
    Hook,
    /// The machine started.
    Boot,
}

impl Trigger {
    fn word(self) -> &'static str {
        match self {
            Trigger::Timer => "timer",
            Trigger::Hook => "hook",
            Trigger::Boot => "boot",
        }
    }
}

/// Who asks for an operation. Every call carries one.
///
/// What kinds of requester there are stays inside the core (OP6): a front end builds one with a function, so another kind can be
/// added without a change to a declaration or to a front end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requester {
    who: Who,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Who {
    Person {
        login: String,
        role: Role,
        front_end: FrontEnd,
    },
    System {
        trigger: Trigger,
        unit: String,
    },
    Package {
        package: String,
        unit: String,
    },
}

impl Requester {
    /// A person who is signed in: their login name, what they may do and the program they use.
    pub fn person(login: impl Into<String>, role: Role, front_end: FrontEnd) -> Requester {
        Requester {
            who: Who::Person {
                login: login.into(),
                role,
                front_end,
            },
        }
    }

    /// A package's own timer or service (ADR 0045 O9): it may call only the operations of that package that take `timer`.
    pub fn package(package: impl Into<String>, unit: impl Into<String>) -> Requester {
        Requester {
            who: Who::Package {
                package: package.into(),
                unit: unit.into(),
            },
        }
    }

    /// The system itself, with nobody asking: what made it ask, and the systemd unit that asks.
    pub fn system(trigger: Trigger, unit: impl Into<String>) -> Requester {
        Requester {
            who: Who::System {
                trigger,
                unit: unit.into(),
            },
        }
    }
}

/// The caller word of a request to a program (ADR 0010): `cli`, `web` or `boot` for the system's own.
pub(crate) fn caller_word(requester: &Requester) -> &'static str {
    match &requester.who {
        Who::Person {
            front_end: FrontEnd::Web,
            ..
        } => "web",
        Who::Person { .. } => "cli",
        Who::System { .. } | Who::Package { .. } => "boot",
    }
}

/// OP6: whether `requester` may call the operation that `declaration` describes.
///
/// A hook and the boot ask without a person too, so they need [`Caller::Timer`] like a timer.
///
/// # Errors
///
/// [`Error::Refused`] with the reason when the role is too low or the operation does not take calls by this way.
pub(crate) fn check(requester: &Requester, declaration: &Declaration) -> Result<()> {
    let rule = Rule {
        name: declaration.name,
        package: None,
        role: declaration.role,
        callers: declaration.callers,
    };
    check_rule(requester, &rule)
}

/// What OP6 looks at, for an operation of the core or of a package.
pub(crate) struct Rule<'a> {
    pub(crate) name: &'a str,
    /// The package that declares it; None for the core.
    pub(crate) package: Option<&'a str>,
    pub(crate) role: Role,
    pub(crate) callers: &'a [Caller],
}

/// As [`check`], for a rule that is not a constant.
pub(crate) fn check_rule(requester: &Requester, rule: &Rule<'_>) -> Result<()> {
    let name = rule.name;
    match &requester.who {
        Who::Person {
            login,
            role,
            front_end,
        } => {
            if *role < rule.role {
                return Err(Error::refused(format!(
                    "{name} needs the role {}; {login} has the role {}",
                    rule.role.word(),
                    role.word()
                )));
            }
            if !rule.callers.contains(&Caller::from(*front_end)) {
                let place = match front_end {
                    FrontEnd::Cli => "the command line",
                    FrontEnd::Web => "the web interface",
                };
                return Err(Error::refused(format!(
                    "{name} cannot be called from {place}"
                )));
            }
        }
        Who::System { trigger, unit } => {
            if !rule.callers.contains(&Caller::Timer) {
                return Err(Error::refused(format!(
                    "{name} needs a person; the {} unit {unit} cannot call it",
                    trigger.word()
                )));
            }
        }
        Who::Package { package, unit } => {
            if rule.package != Some(package.as_str()) || !rule.callers.contains(&Caller::Timer) {
                return Err(Error::refused(format!(
                    "{name} cannot be called by the unit {unit} of the package {package}"
                )));
            }
        }
    }
    Ok(())
}

//! The changes of users that need no password: `users lock`, `users unlock`, `users flush` and `users membership` (the actions `lock`,
//! `unlock`, `flush` and `membership` of scripts/user-change.sh). Each runs as a job. The plan has the lines of the script, with the same
//! `command` line (the script and its words, as the script writes them); a refusal has the text of the check that refuses it.

mod add;
mod edit;
mod group_add;
mod lock;
mod membership;
mod password;

#[cfg(test)]
pub(crate) use add::UserAddInput;
pub(crate) use add::UsersUserAdd;
#[cfg(test)]
pub(crate) use edit::EditInput;
pub(crate) use edit::{UsersGroupEdit, UsersUserEdit};
pub(crate) use group_add::UsersGroupAdd;
pub(crate) use lock::{UsersFlush, UsersLock, UsersUnlock};
#[cfg(test)]
pub(crate) use membership::MembershipInput;
pub(crate) use membership::UsersMembership;
pub use password::USER_PASSWORD;
pub(crate) use password::UsersPassword;

use super::ldif::Want;
use super::list::UserLines;
use super::{backend, domain};
use crate::ops::{AfterInterrupt, CancelClass, ChangeDeclaration, Danger, RunMode, TimeRule};
use crate::system::{Host, UsersBackend};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The change half of all of them: quick, and safe to start again (a locked account stays locked, a member stays a member).
const USERS_CHANGE: ChangeDeclaration = ChangeDeclaration {
    run: RunMode::Job,
    danger: Danger::Normal,
    cancel: CancelClass::Never,
    push_on_success: false,
    time_rule: TimeRule::Limit { seconds: 300 },
    after_interrupt: AfterInterrupt::SafeToRepeat,
};

/// What the plan found, and the job finds again: how the plan is headed and the command it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PlanFacts {
    /// The heading of the plan.
    pub(crate) heading: String,
    /// The `command` line of the plan.
    pub(crate) command: String,
    /// Steps the script prints after its notes (the groups of a new user).
    #[serde(default)]
    pub(crate) late_steps: Vec<String>,
}

/// The name of a user or group a change is about.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NameInput {
    /// The login name or the name of the group.
    pub(crate) name: String,
}

/// The refusal of a check, with the text the script's dry run gives (the mark and the polite prefix are not part of it).
fn refused(text: impl Into<String>) -> Error {
    Error::refused(text.into())
}

/// The first column of the lines of `users list` or `users groups`, as `manage-users.sh --list | cut -f1` gives it; empty when the read
/// fails (the script says `|| true`).
fn names(host: &Host, want: Want) -> Vec<String> {
    super::list::lines_of(host, want)
        .map(|lines: UserLines| {
            lines
                .0
                .iter()
                .filter_map(|line| line.split('\t').next().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// `has_line` of user-change.sh: whole name, without regard to case.
fn has_name(names: &[String], wanted: &str) -> bool {
    names.iter().any(|name| name.eq_ignore_ascii_case(wanted))
}

/// The back end, as `users_backend` chooses it.
fn is_local(host: &Host) -> Result<bool> {
    Ok(backend(host)? == UsersBackend::Local)
}

/// `has_user` of manage-users.sh for the dry run of `--enable` and `--disable`: the domain compares without regard to case, the local
/// back end exactly; a domain controller that is not there or not running is refused with its words.
fn check_user(host: &Host, name: &str) -> Result<()> {
    let known = if is_local(host)? {
        let accounts = host
            .accounts()
            .passdb()
            .map_err(|error| refused("the check failed without a message").because(error))?;
        accounts.iter().any(|account| account.name == name)
    } else {
        let found = domain::directory(host, Want::Users)?;
        found
            .iter()
            .filter_map(|line| line.split('\t').next())
            .any(|known| known.eq_ignore_ascii_case(name))
    };
    if known {
        Ok(())
    } else {
        Err(refused(format!("No user called '{name}'.")))
    }
}

/// A refusal that has a code of its own in scripts/lib/error-codes.tsv; the front end reads it from the cause of the error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserRefusal {
    /// Domain Users was chosen as a group (`user.group-forbidden`).
    GroupForbidden,
    /// A group that does not exist was named (`user.group-unknown`).
    GroupUnknown,
}

impl UserRefusal {
    /// The code of the refusal.
    pub fn code(self) -> &'static str {
        match self {
            UserRefusal::GroupForbidden => "user.group-forbidden",
            UserRefusal::GroupUnknown => "user.group-unknown",
        }
    }

    /// The refusal as an error with `text` that carries `self` as its cause.
    fn refused(self, text: impl Into<String>) -> Error {
        Error::refused(text.into()).because(self)
    }
}

impl std::fmt::Display for UserRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for UserRefusal {}

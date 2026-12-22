//! The operations on the users and groups of the server: `users list` and `users groups`, the reads of `hs sys users list|groups`
//! (scripts/manage-users.sh `--list` and `--groups`). A server with a domain asks the domain controller; one without reads the local
//! accounts (scripts/lib/users-local.sh).

mod change;
mod details;
pub(crate) mod domain;
mod ldif;
mod list;
mod local;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_add;
#[cfg(test)]
mod tests_change;
#[cfg(test)]
mod tests_edit;
#[cfg(test)]
mod tests_group;
#[cfg(test)]
mod tests_password;

pub use change::{USER_PASSWORD, UserRefusal};
pub(crate) use change::{
    UsersFlush, UsersGroupAdd, UsersGroupEdit, UsersLock, UsersMembership, UsersPassword,
    UsersUnlock, UsersUserAdd, UsersUserEdit,
};
pub(crate) use details::{UsersDetails, UsersGroupDetails};
pub(crate) use domain::controller_name;
pub(crate) use list::{UsersGroups, UsersList};

use crate::Result;
use crate::ops::parts::capability_is_on as is_on;
use crate::system::{Host, UsersBackend};

/// `users_backend` of scripts/lib/users-backend.sh: the setting of the environment, else the capability `ad`.
fn backend(host: &Host) -> Result<UsersBackend> {
    if let Some(chosen) = host.accounts().backend_override() {
        return Ok(chosen);
    }
    Ok(if is_on("ad", host)? {
        UsersBackend::Domain
    } else {
        UsersBackend::Local
    })
}

/// `sort -f` in the C locale, as the shell sorts the lines: the letters are compared as capitals, byte by byte, and lines that are the same
/// that way by their bytes.
fn sorted_folded(mut lines: Vec<String>) -> Vec<String> {
    let folded = |line: &str| {
        line.bytes()
            .map(|byte| byte.to_ascii_uppercase())
            .collect::<Vec<u8>>()
    };
    lines.sort_by(|first, second| {
        folded(first)
            .cmp(&folded(second))
            .then_with(|| first.as_bytes().cmp(second.as_bytes()))
    });
    lines
}

//! `users list` and `users groups`: the users of the server with their state and groups, and the groups with their members. The lines are
//! those of `manage-users.sh --list` and `--groups`, byte for byte (tests/users-list-rust.sh compares them).

use super::ldif::Want;
use super::{backend, domain, local, sorted_folded};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Host, UsersBackend};

/// The operation `users list`.
pub(crate) struct UsersList;

/// The operation `users groups`.
pub(crate) struct UsersGroups;

/// The lines of an answer.
pub(crate) struct UserLines(pub(super) Vec<String>);

impl SysLines for UserLines {
    fn sys_lines(&self) -> String {
        let mut text = String::new();
        for line in &self.0 {
            text.push_str(line);
            text.push('\n');
        }
        text
    }
}

pub(super) fn lines_of(host: &Host, want: Want) -> Result<UserLines> {
    let lines = match backend(host)? {
        UsersBackend::Domain => domain::directory(host, want)?,
        UsersBackend::Local => local::lines(host, want)?,
    };
    Ok(UserLines(sorted_folded(lines)))
}

impl Read for UsersList {
    type Input = NoInput;
    type Output = UserLines;

    const DECLARATION: Declaration = Declaration {
        name: "users list",
        summary: "The users with their state and groups",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    /// None: the directory is no resource a lock or a signal knows.
    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<UserLines> {
        lines_of(host, Want::Users)
    }
}

impl Read for UsersGroups {
    type Input = NoInput;
    type Output = UserLines;

    const DECLARATION: Declaration = Declaration {
        name: "users groups",
        summary: "The groups with their members",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<UserLines> {
        lines_of(host, Want::Groups)
    }
}

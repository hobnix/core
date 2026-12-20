//! The users and groups of a server without a domain, as the local back end of scripts/manage-users.sh reads them
//! (scripts/lib/users-local.sh): the Samba password database (`pdbedit`) and the Unix groups and accounts (`getent`). The settings that
//! choose the back end and the domain controller (`HS_USERS_BACKEND`, `HS_DC`) are read here once (SA3).

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::time::Duration;

/// A read has a time limit; the shell it replaces had none, a hung tool must not hang the list.
const TIME_LIMIT: Duration = Duration::from_secs(20);
/// A list longer than this is cut: no home server has so many accounts.
const OUTPUT_LIMIT: usize = 4 << 20;
/// The ids of the groups this back end manages.
const FIRST_GROUP_ID: u64 = 2000;
const LAST_GROUP_ID: u64 = 2999;

/// Where the users of the server live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsersBackend {
    /// On the domain controller (`ad`).
    Domain,
    /// Unix accounts with a Samba password.
    Local,
}

/// One account of the Samba password database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassdbAccount {
    /// The Unix name.
    pub name: String,
    /// False when the account is locked (a `D` in its flags).
    pub is_enabled: bool,
}

/// One group of the ids 2000 to 2999.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedGroup {
    /// The name.
    pub name: String,
    /// The members as the group file writes them, comma separated, maybe empty.
    pub members: String,
}

/// The accounts of the server.
pub trait Accounts: fmt::Debug + Send + Sync {
    /// Read. `HS_USERS_BACKEND` when it is `ad` or `local`; None otherwise (the capability `ad` decides then).
    fn backend_override(&self) -> Option<UsersBackend>;

    /// Read. `HS_DC`, the instance that is the domain controller, when it is set and not empty.
    fn domain_controller_override(&self) -> Option<String>;

    /// Read. The accounts of the password database (`pdbedit -L -v`), in its order.
    ///
    /// # Errors
    /// `NotFound` without `pdbedit`, `TimedOut`, `Exited` when it fails (the shell ends there too).
    fn passdb(&self) -> Result<Vec<PassdbAccount>, SystemError>;

    /// Read. The groups with an id of 2000 to 2999 (`getent group`), in the order of the file; none when `getent` is not there or fails.
    ///
    /// # Errors
    /// `TimedOut`.
    fn shared_groups(&self) -> Result<Vec<SharedGroup>, SystemError>;

    /// Read. The full name of an account: the first part of the comment of its `getent passwd` line, empty when it has none or the
    /// account is not found.
    ///
    /// # Errors
    /// `TimedOut`.
    fn full_name(&self, user: &str) -> Result<String, SystemError>;
}

/// The [`Accounts`] of this machine.
#[derive(Debug)]
pub(crate) struct AccountsTool {
    pdbedit: Option<Program>,
    getent: Option<Program>,
    search_path: OsString,
    backend: Option<UsersBackend>,
    controller: Option<String>,
}

impl AccountsTool {
    pub(crate) fn new(config: &Config) -> AccountsTool {
        AccountsTool {
            pdbedit: config.program("pdbedit"),
            getent: config.program("getent"),
            search_path: config.search_path().to_os_string(),
            backend: match config.filled("HS_USERS_BACKEND") {
                Some("ad") => Some(UsersBackend::Domain),
                Some("local") => Some(UsersBackend::Local),
                _ => None,
            },
            controller: config.filled("HS_DC").map(str::to_string),
        }
    }

    /// The output of `program` when it ended with success, None when it did not or is not there (the shell says `|| true`).
    fn printed(
        &self,
        program: Option<&Program>,
        args: &[&str],
    ) -> Result<Option<String>, SystemError> {
        let Some(program) = program else {
            return Ok(None);
        };
        let finished = process::run(
            &self.call(program, args),
            SystemName::Accounts,
            "run",
            "getent",
        )?;
        Ok((finished.code == Some(0))
            .then(|| String::from_utf8_lossy(&finished.stdout).into_owned()))
    }

    fn call<'a>(&'a self, program: &'a Program, args: &'a [&'a str]) -> Call<'a> {
        Call {
            program,
            args,
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        }
    }
}

/// The accounts of the text of `pdbedit -L -v`: blocks that end with a line of dashes; the name is what follows `Unix username:`, the
/// account is locked when what follows the first `[` of `Account Flags:` has a `D`.
pub(super) fn parse_passdb(text: &str) -> Vec<PassdbAccount> {
    let mut accounts = Vec::new();
    let (mut name, mut flags) = (String::new(), String::new());
    let mut emit = |account_name: &mut String, account_flags: &mut String| {
        if !account_name.is_empty() {
            accounts.push(PassdbAccount {
                name: account_name.clone(),
                is_enabled: !account_flags.contains('D'),
            });
        }
        account_name.clear();
        account_flags.clear();
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Unix username:") {
            name = rest.trim_start_matches([' ', '\t']).to_string();
        } else if line.starts_with("Account Flags:") {
            flags = line.find('[').map_or(String::new(), |at| {
                line.get(at..).unwrap_or_default().to_string()
            });
        } else if !line.is_empty() && line.chars().all(|character| character == '-') {
            emit(&mut name, &mut flags);
        }
    }
    emit(&mut name, &mut flags);
    accounts
}

/// The groups of `getent group` lines whose third field is a number from 2000 to 2999.
pub(super) fn parse_groups(text: &str) -> Vec<SharedGroup> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            let id: u64 = fields.nth(1)?.trim().parse().ok()?;
            let members = fields.next().unwrap_or_default();
            (FIRST_GROUP_ID..=LAST_GROUP_ID)
                .contains(&id)
                .then(|| SharedGroup {
                    name: name.to_string(),
                    members: members.to_string(),
                })
        })
        .collect()
}

/// The comment field of a passwd line up to its first comma.
pub(super) fn parse_full_name(line: &str) -> String {
    let comment = line.split(':').nth(4).unwrap_or_default();
    comment.split(',').next().unwrap_or_default().to_string()
}

impl Accounts for AccountsTool {
    fn backend_override(&self) -> Option<UsersBackend> {
        self.backend
    }

    fn domain_controller_override(&self) -> Option<String> {
        self.controller.clone()
    }

    fn passdb(&self) -> Result<Vec<PassdbAccount>, SystemError> {
        let fail = |kind| SystemError::new(SystemName::Accounts, "run", "pdbedit", kind);
        let Some(program) = &self.pdbedit else {
            return Err(fail(SystemErrorKind::NotFound));
        };
        let finished = process::run(
            &self.call(program, &["-L", "-v"]),
            SystemName::Accounts,
            "run",
            "pdbedit",
        )?;
        if finished.code != Some(0) {
            return Err(fail(SystemErrorKind::Exited(finished.code)));
        }
        Ok(parse_passdb(&String::from_utf8_lossy(&finished.stdout)))
    }

    fn shared_groups(&self) -> Result<Vec<SharedGroup>, SystemError> {
        let text = self.printed(self.getent.as_ref(), &["group"])?;
        Ok(text.map(|text| parse_groups(&text)).unwrap_or_default())
    }

    fn full_name(&self, user: &str) -> Result<String, SystemError> {
        let text = self.printed(self.getent.as_ref(), &["passwd", user])?;
        Ok(text
            .and_then(|text| text.lines().next().map(parse_full_name))
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests;

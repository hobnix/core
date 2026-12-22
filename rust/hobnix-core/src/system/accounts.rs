//! The users and groups of a server without a domain, as the local back end of scripts/manage-users.sh reads them
//! (scripts/lib/users-local.sh): the Samba password database (`pdbedit`) and the Unix groups and accounts (`getent`). The settings that
//! choose the back end and the domain controller (`HS_USERS_BACKEND`, `HS_DC`) are read here once (SA3).

mod parse;
mod types;

use self::parse::{parse_full_name, parse_groups, parse_passdb};
pub use self::types::{PassdbAccount, SharedGroup, UsersBackend};
use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use crate::Secret;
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

    /// Read. The path of `manage-users.sh` as the plan of a change shows it in its `command` line: `HS_MANAGE_USERS`, else the scripts folder
    /// (`HS_SCRIPTS`) and the name.
    fn manage_users_script(&self) -> String;

    /// Read. The path of `user-change.sh` in the folder of the scripts, as the plan shows it (`HS_SCRIPTS`; the bare name without it).
    fn user_change_script(&self) -> String;

    /// Change. Locks or unlocks the Samba login of a local account (`smbpasswd -d` or `-e`).
    ///
    /// # Errors
    /// `NotFound` without `smbpasswd`, `Exited` when it fails.
    fn set_local_lock(&self, user: &str, is_locked: bool) -> Result<(), SystemError>;

    /// Change. Puts a local account into a group, or takes it out (`gpasswd -a` or `-d`).
    ///
    /// # Errors
    /// As [`Accounts::set_local_lock`].
    fn set_local_member(&self, user: &str, group: &str, is_member: bool)
    -> Result<(), SystemError>;

    /// Read. Whether a Unix group of this name exists, whatever its id (`getent group`).
    ///
    /// # Errors
    /// `TimedOut`.
    fn has_unix_group(&self, group: &str) -> Result<bool, SystemError>;

    /// Change. Creates a local group with an id of 2000 to 2999 (`groupadd`).
    ///
    /// # Errors
    /// As [`Accounts::set_local_lock`].
    fn add_local_group(&self, group: &str) -> Result<(), SystemError>;

    /// Change. Creates a local account for the file server only: no shell, no home, the group `users`, an id of 2000 to 2999
    /// (`useradd`). Its Samba password is set next with [`Accounts::set_local_password`].
    ///
    /// # Errors
    /// As [`Accounts::set_local_lock`].
    fn add_local_user(&self, user: &str, full_name: &str) -> Result<(), SystemError>;

    /// Change. Removes a local account again (`userdel`), when its Samba password could not be set.
    ///
    /// # Errors
    /// As [`Accounts::set_local_lock`].
    fn remove_local_user(&self, user: &str) -> Result<(), SystemError>;

    /// Change. Sets the full name of a local account (`usermod -c <full name> -- <user>`); an empty name clears it.
    ///
    /// # Errors
    /// As [`Accounts::set_local_lock`].
    fn set_local_full_name(&self, user: &str, full_name: &str) -> Result<(), SystemError>;

    /// Read. Whether the Unix account `user` exists (`getent passwd`), a Samba login or not.
    ///
    /// # Errors
    /// `TimedOut`.
    fn has_account(&self, user: &str) -> Result<bool, SystemError>;

    /// Change. Sets the Samba password of a local account, which it creates in the password database when it is not there
    /// (`smbpasswd -s -a`; the password is written twice to its input, never to an argument).
    ///
    /// # Errors
    /// As [`Accounts::set_local_lock`]; the error carries no text of the tool.
    fn set_local_password(&self, user: &str, password: &Secret) -> Result<(), SystemError>;

    /// Change. Makes the file server forget its cached users and groups (`net cache flush`).
    ///
    /// # Errors
    /// As [`Accounts::set_local_lock`].
    fn flush_cache(&self) -> Result<(), SystemError>;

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
    smbpasswd: Option<Program>,
    gpasswd: Option<Program>,
    usermod: Option<Program>,
    useradd: Option<Program>,
    groupadd: Option<Program>,
    userdel: Option<Program>,
    nologin: String,
    net: Option<Program>,
    scripts: String,
    manage_users: Option<String>,
    search_path: OsString,
    backend: Option<UsersBackend>,
    controller: Option<String>,
}

impl AccountsTool {
    pub(crate) fn new(config: &Config) -> AccountsTool {
        AccountsTool {
            pdbedit: config.program("pdbedit"),
            getent: config.program("getent"),
            smbpasswd: config.program("smbpasswd"),
            gpasswd: config.program("gpasswd"),
            usermod: config.program("usermod"),
            useradd: config.program("useradd"),
            groupadd: config.program("groupadd"),
            userdel: config.program("userdel"),
            nologin: config
                .filled("HS_NOLOGIN")
                .unwrap_or("/run/current-system/sw/bin/nologin")
                .to_string(),
            net: config.program("net"),
            scripts: config.filled("HS_SCRIPTS").unwrap_or_default().to_string(),
            manage_users: config.filled("HS_MANAGE_USERS").map(str::to_string),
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

impl AccountsTool {
    /// Runs `program` with `args` and waits; a failure is an error. For the changes below, whose arguments are names the caller has checked.
    fn change(
        &self,
        program: Option<&Program>,
        name: &str,
        args: &[&str],
    ) -> Result<(), SystemError> {
        let fail = |kind| SystemError::new(SystemName::Accounts, "run", name.to_string(), kind);
        let Some(program) = program else {
            return Err(fail(SystemErrorKind::NotFound));
        };
        let finished = process::run(&self.call(program, args), SystemName::Accounts, "run", name)?;
        if finished.code == Some(0) {
            Ok(())
        } else {
            Err(fail(SystemErrorKind::Exited(finished.code)))
        }
    }
}

impl Accounts for AccountsTool {
    fn manage_users_script(&self) -> String {
        self.manage_users
            .clone()
            .unwrap_or_else(|| format!("{}/manage-users.sh", self.scripts))
    }

    fn user_change_script(&self) -> String {
        format!("{}/user-change.sh", self.scripts)
    }

    fn set_local_lock(&self, user: &str, is_locked: bool) -> Result<(), SystemError> {
        let flag = if is_locked { "-d" } else { "-e" };
        self.change(self.smbpasswd.as_ref(), "smbpasswd", &[flag, user])
    }

    fn set_local_member(
        &self,
        user: &str,
        group: &str,
        is_member: bool,
    ) -> Result<(), SystemError> {
        let flag = if is_member { "-a" } else { "-d" };
        self.change(self.gpasswd.as_ref(), "gpasswd", &[flag, user, "--", group])
    }

    fn has_account(&self, user: &str) -> Result<bool, SystemError> {
        Ok(self
            .printed(self.getent.as_ref(), &["passwd", user])?
            .is_some())
    }

    fn set_local_password(&self, user: &str, password: &Secret) -> Result<(), SystemError> {
        let fail = |kind| SystemError::new(SystemName::Accounts, "run", user.to_string(), kind);
        let Some(program) = self.smbpasswd.as_ref() else {
            return Err(fail(SystemErrorKind::NotFound));
        };
        // the tool asks twice
        let twice = Secret::new(format!("{0}\n{0}\n", password.expose()));
        let args = ["-s", "-a", user];
        let mut call = self.call(program, &args);
        call.streams = Streams::Unkept {
            stdin: Stdin::Secret(&twice),
            stderr: Stderr::Dropped,
        };
        let finished = process::run(&call, SystemName::Accounts, "run", user)?;
        if finished.code == Some(0) {
            Ok(())
        } else {
            Err(fail(SystemErrorKind::Exited(finished.code)))
        }
    }

    fn has_unix_group(&self, group: &str) -> Result<bool, SystemError> {
        Ok(self
            .printed(self.getent.as_ref(), &["group", group])?
            .is_some())
    }

    fn add_local_group(&self, group: &str) -> Result<(), SystemError> {
        self.change(
            self.groupadd.as_ref(),
            "groupadd",
            &["-K", "GID_MIN=2000", "-K", "GID_MAX=2999", "--", group],
        )
    }

    fn add_local_user(&self, user: &str, full_name: &str) -> Result<(), SystemError> {
        self.change(
            self.useradd.as_ref(),
            "useradd",
            &[
                "-K",
                "UID_MIN=2000",
                "-K",
                "UID_MAX=2999",
                "-g",
                "users",
                "-M",
                "-d",
                "/var/empty",
                "-s",
                &self.nologin,
                "-c",
                full_name,
                "--",
                user,
            ],
        )
    }

    fn remove_local_user(&self, user: &str) -> Result<(), SystemError> {
        self.change(self.userdel.as_ref(), "userdel", &["--", user])
    }

    fn set_local_full_name(&self, user: &str, full_name: &str) -> Result<(), SystemError> {
        self.change(
            self.usermod.as_ref(),
            "usermod",
            &["-c", full_name, "--", user],
        )
    }

    fn flush_cache(&self) -> Result<(), SystemError> {
        self.change(self.net.as_ref(), "net", &["cache", "flush"])
    }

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

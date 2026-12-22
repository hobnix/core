//! A fake of the accounts: what a test puts in is what it gets.

use crate::Secret;
use crate::system::accounts::{Accounts, PassdbAccount, SharedGroup, UsersBackend};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::fake::Changes;
use std::collections::BTreeMap;

/// The fake [`Accounts`].
#[derive(Debug, Clone, Default)]
pub struct FakeAccounts {
    /// `HS_USERS_BACKEND`.
    pub backend: Option<UsersBackend>,
    /// `HS_DC`.
    pub controller: Option<String>,
    /// The accounts of the password database; None is a `pdbedit` that fails.
    pub passdb: Option<Vec<PassdbAccount>>,
    /// The groups of the ids 2000 to 2999.
    pub groups: Vec<SharedGroup>,
    /// The full name of each account; one that is not in it has none.
    pub full_names: BTreeMap<String, String>,
    /// The folder of the scripts (`HS_SCRIPTS`); empty is none.
    pub scripts: String,
    /// The Unix groups that exist besides those of the ids 2000 to 2999.
    pub unix_groups: Vec<String>,
    /// The Unix accounts that exist besides the password database.
    pub unix_accounts: Vec<String>,
    /// What each [`Accounts::set_local_password`] was given on its input, as `<user> <text>`.
    pub inputs: Changes,
    /// True when only setting a Samba password fails (the account is then taken out again).
    pub is_password_failing: bool,
    /// True when a change fails.
    pub is_change_failing: bool,
    /// The change calls: `lock <user>`, `unlock <user>`, `add <user> <group>`, `remove <user> <group>`, `flush`.
    pub changes: Changes,
}

impl FakeAccounts {
    fn changed(&self, call: String) -> Result<(), SystemError> {
        self.changes.record(call);
        if self.is_change_failing {
            return Err(SystemError::new(
                SystemName::Accounts,
                "run",
                "a tool",
                SystemErrorKind::Exited(Some(1)),
            ));
        }
        Ok(())
    }
}

impl Accounts for FakeAccounts {
    fn manage_users_script(&self) -> String {
        format!("{}/manage-users.sh", self.scripts)
    }

    fn user_change_script(&self) -> String {
        format!("{}/user-change.sh", self.scripts)
    }

    fn set_local_lock(&self, user: &str, is_locked: bool) -> Result<(), SystemError> {
        self.changed(format!(
            "{} {user}",
            if is_locked { "lock" } else { "unlock" }
        ))
    }

    fn set_local_member(
        &self,
        user: &str,
        group: &str,
        is_member: bool,
    ) -> Result<(), SystemError> {
        self.changed(format!(
            "{} {user} {group}",
            if is_member { "add" } else { "remove" }
        ))
    }

    fn has_account(&self, user: &str) -> Result<bool, SystemError> {
        Ok(self.unix_accounts.iter().any(|known| known == user))
    }

    fn set_local_password(&self, user: &str, password: &Secret) -> Result<(), SystemError> {
        self.inputs.record(format!("{user} {}", password.expose()));
        if self.is_password_failing {
            self.changes.record(format!("password {user}"));
            return Err(SystemError::new(
                SystemName::Accounts,
                "run",
                "a tool",
                SystemErrorKind::Exited(Some(1)),
            ));
        }
        self.changed(format!("password {user}"))
    }

    fn has_unix_group(&self, group: &str) -> Result<bool, SystemError> {
        let shared = self.groups.iter().any(|known| known.name == group);
        Ok(shared || self.unix_groups.iter().any(|known| known == group))
    }

    fn add_local_group(&self, group: &str) -> Result<(), SystemError> {
        self.changed(format!("groupadd {group}"))
    }

    fn add_local_user(&self, user: &str, full_name: &str) -> Result<(), SystemError> {
        self.changed(format!("useradd {user} {full_name}"))
    }

    fn remove_local_user(&self, user: &str) -> Result<(), SystemError> {
        self.changed(format!("userdel {user}"))
    }

    fn set_local_full_name(&self, user: &str, full_name: &str) -> Result<(), SystemError> {
        self.changed(format!("full-name {user} {full_name}"))
    }

    fn flush_cache(&self) -> Result<(), SystemError> {
        self.changed("flush".to_string())
    }

    fn backend_override(&self) -> Option<UsersBackend> {
        self.backend
    }

    fn domain_controller_override(&self) -> Option<String> {
        self.controller.clone()
    }

    fn passdb(&self) -> Result<Vec<PassdbAccount>, SystemError> {
        self.passdb.clone().ok_or_else(|| {
            SystemError::new(
                SystemName::Accounts,
                "run",
                "pdbedit",
                SystemErrorKind::Exited(Some(1)),
            )
        })
    }

    fn shared_groups(&self) -> Result<Vec<SharedGroup>, SystemError> {
        Ok(self.groups.clone())
    }

    fn full_name(&self, user: &str) -> Result<String, SystemError> {
        Ok(self.full_names.get(user).cloned().unwrap_or_default())
    }
}

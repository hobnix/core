//! A fake of the accounts: what a test puts in is what it gets.

use crate::system::accounts::{Accounts, PassdbAccount, SharedGroup, UsersBackend};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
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
}

impl Accounts for FakeAccounts {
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

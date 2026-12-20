//! The test helpers of the machine file and the accounts, apart from host.rs, which holds the adapters.

use super::Host;
use crate::system::{Accounts, Machine};

impl Host {
    /// The same bundle with this machine.
    #[must_use]
    pub fn with_machine(self, machine: Box<dyn Machine>) -> Host {
        Host { machine, ..self }
    }

    /// The same bundle with these accounts.
    #[must_use]
    pub fn with_accounts(self, accounts: Box<dyn Accounts>) -> Host {
        Host { accounts, ..self }
    }
}

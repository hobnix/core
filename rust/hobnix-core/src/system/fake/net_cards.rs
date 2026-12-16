//! A fake of the network cards: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::net_cards::NetCards;
use std::collections::BTreeSet;

/// The fake [`NetCards`].
#[derive(Debug, Clone, Default)]
pub struct FakeNetCards {
    /// The interfaces that exist.
    pub interfaces: BTreeSet<String>,
    /// Those of them that are physical cards.
    pub physical: BTreeSet<String>,
    /// Those that have a cable.
    pub cabled: BTreeSet<String>,
    /// The address of `br0`; None is none.
    pub host_address: Option<String>,
}

impl FakeNetCards {
    /// A fake with these cards, each physical and with a cable, and these other interfaces (a bridge, say).
    pub fn with(cards: &[&str], others: &[&str]) -> FakeNetCards {
        let names = |list: &[&str]| list.iter().map(|name| (*name).to_string()).collect();
        FakeNetCards {
            interfaces: cards
                .iter()
                .chain(others)
                .map(|name| (*name).to_string())
                .collect(),
            physical: names(cards),
            cabled: names(cards),
            host_address: None,
        }
    }
}

impl NetCards for FakeNetCards {
    fn exists(&self, name: &str) -> Result<bool, SystemError> {
        Ok(self.interfaces.contains(name))
    }

    fn is_physical(&self, name: &str) -> Result<bool, SystemError> {
        Ok(self.physical.contains(name))
    }

    fn has_cable(&self, name: &str) -> Result<bool, SystemError> {
        Ok(self.cabled.contains(name))
    }

    fn host_address(&self) -> Result<Option<String>, SystemError> {
        Ok(self.host_address.clone())
    }
}

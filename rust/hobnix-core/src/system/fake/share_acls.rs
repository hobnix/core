//! A fake of the share ACLs of Samba: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::share_acls::ShareAcls;
use std::collections::BTreeMap;

/// The fake [`ShareAcls`].
#[derive(Debug, Clone, Default)]
pub struct FakeShareAcls {
    /// Whether this runs as root.
    pub is_root: bool,
    /// What `testparm` prints.
    pub security: String,
    /// What `net conf listshares` prints.
    pub shares: String,
    /// What `sharesec <share> --view` prints, by share.
    pub views: BTreeMap<String, String>,
}

impl ShareAcls for FakeShareAcls {
    fn is_root(&self) -> Result<bool, SystemError> {
        Ok(self.is_root)
    }

    fn security(&self) -> Result<String, SystemError> {
        Ok(self.security.clone())
    }

    fn listed_shares(&self) -> Result<String, SystemError> {
        Ok(self.shares.clone())
    }

    fn view(&self, share: &str) -> Result<String, SystemError> {
        Ok(self.views.get(share).cloned().unwrap_or_default())
    }
}

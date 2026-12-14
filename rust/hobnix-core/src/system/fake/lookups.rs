//! A fake of the lists of names: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::lookups::Lookups;

/// The fake [`Lookups`].
#[derive(Debug, Clone, Default)]
pub struct FakeLookups {
    /// The pools.
    pub pools: Vec<String>,
    /// The instances.
    pub instances: Vec<String>,
    /// The users.
    pub users: Vec<String>,
    /// The groups.
    pub groups: Vec<String>,
    /// The disks.
    pub disks: Vec<String>,
}

impl Lookups for FakeLookups {
    fn pools(&self) -> Result<Vec<String>, SystemError> {
        Ok(self.pools.clone())
    }

    fn instance_names(&self) -> Result<Vec<String>, SystemError> {
        Ok(self.instances.clone())
    }

    fn users(&self, _domain: bool) -> Result<Vec<String>, SystemError> {
        Ok(self.users.clone())
    }

    fn groups(&self, _domain: bool) -> Result<Vec<String>, SystemError> {
        Ok(self.groups.clone())
    }

    fn disk_ids(&self) -> Result<Vec<String>, SystemError> {
        Ok(self.disks.clone())
    }
}

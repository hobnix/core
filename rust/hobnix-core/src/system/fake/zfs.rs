//! A fake of ZFS: the datasets a test puts in have a size, the others have none.

use crate::system::error::SystemError;
use crate::system::zfs::Zfs;
use std::collections::{BTreeMap, BTreeSet};

/// The fake [`Zfs`]. It only reads, so it records nothing.
#[derive(Debug, Clone, Default)]
pub struct FakeZfs {
    /// The bytes each dataset uses.
    pub used: BTreeMap<String, u64>,
    /// The datasets that exist (the ones in `used` exist as well).
    pub datasets: BTreeSet<String>,
    /// The `zfs` program is not installed.
    pub missing: bool,
}

impl Zfs for FakeZfs {
    fn used_bytes(&self, dataset: &str) -> Result<Option<u64>, SystemError> {
        Ok(self.used.get(dataset).copied())
    }

    fn is_installed(&self) -> bool {
        !self.missing
    }

    fn dataset_exists(&self, dataset: &str) -> Result<bool, SystemError> {
        Ok(self.datasets.contains(dataset) || self.used.contains_key(dataset))
    }
}

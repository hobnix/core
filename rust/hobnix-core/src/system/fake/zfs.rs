//! A fake of ZFS: the datasets a test puts in have a size, the others have none.

use crate::system::error::SystemError;
use crate::system::zfs::Zfs;
use std::collections::BTreeMap;

/// The fake [`Zfs`]. It only reads, so it records nothing.
#[derive(Debug, Clone, Default)]
pub struct FakeZfs {
    /// The bytes each dataset uses.
    pub used: BTreeMap<String, u64>,
}

impl Zfs for FakeZfs {
    fn used_bytes(&self, dataset: &str) -> Result<Option<u64>, SystemError> {
        Ok(self.used.get(dataset).copied())
    }
}

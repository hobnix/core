//! A fake of the storage pools of Incus: what a test puts in is what it gets.

use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::{StoragePool, StoragePools};

/// The fake [`StoragePools`].
#[derive(Debug, Clone, Default)]
pub struct FakeStoragePools {
    /// The pools, in the order Incus lists them.
    pub pools: Vec<StoragePool>,
    /// When set, the list fails this way.
    pub failure: Option<SystemErrorKind>,
}

impl StoragePools for FakeStoragePools {
    fn pools(&self) -> Result<Vec<StoragePool>, SystemError> {
        match self.failure {
            Some(kind) => Err(SystemError::new(
                SystemName::Incus,
                "query",
                "/1.0/storage-pools",
                kind,
            )),
            None => Ok(self.pools.clone()),
        }
    }
}

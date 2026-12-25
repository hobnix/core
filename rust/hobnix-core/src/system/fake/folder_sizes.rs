//! A fake of the folder sizes: the paths a test puts in have a size, the others have none.

use crate::system::error::SystemError;
use crate::system::folder_sizes::FolderSizes;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The fake [`FolderSizes`]. It only reads, so it records nothing.
#[derive(Debug, Clone, Default)]
pub struct FakeFolderSizes {
    /// The bytes of each path.
    pub sizes: BTreeMap<PathBuf, u64>,
}

impl FolderSizes for FakeFolderSizes {
    fn apparent_bytes(&self, path: &Path) -> Result<Option<u64>, SystemError> {
        Ok(self.sizes.get(path).copied())
    }
}

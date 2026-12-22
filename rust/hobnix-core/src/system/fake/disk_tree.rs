//! A fake of `lsblk`: the text a test puts in is given back, or an error.

use crate::system::disk_tree::DiskTree;
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use std::path::Path;

/// The fake [`DiskTree`]. It only reads.
#[derive(Debug, Clone, Default)]
pub struct FakeDiskTree {
    /// What `lsblk` prints; None when it fails.
    pub answer: Option<String>,
}

impl DiskTree for FakeDiskTree {
    fn tree(&self, _device: &Path) -> Result<Vec<u8>, SystemError> {
        self.answer
            .as_ref()
            .map(|text| text.clone().into_bytes())
            .ok_or_else(|| {
                SystemError::new(
                    SystemName::Disks,
                    "list",
                    "lsblk",
                    SystemErrorKind::Exited(Some(1)),
                )
            })
    }
}

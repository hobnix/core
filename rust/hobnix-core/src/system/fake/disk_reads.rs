//! A fake of the disk reads of the health check: what a test puts in is what it gets.

use crate::system::disk_reads::{DiskRead, DiskReads};
use crate::system::error::SystemError;
use std::collections::{BTreeMap, BTreeSet};

/// The fake [`DiskReads`].
#[derive(Debug, Clone, Default)]
pub struct FakeDiskReads {
    /// What each read prints.
    pub printed: BTreeMap<DiskRead, String>,
    /// Whether this runs as root.
    pub is_root: bool,
    /// The capabilities that are on.
    pub capabilities: BTreeSet<String>,
}

impl DiskReads for FakeDiskReads {
    fn print(&self, read: DiskRead) -> Result<String, SystemError> {
        Ok(self.printed.get(&read).cloned().unwrap_or_default())
    }

    fn is_root(&self) -> Result<bool, SystemError> {
        Ok(self.is_root)
    }

    fn is_capability_on(&self, name: &str) -> Result<bool, SystemError> {
        Ok(self.capabilities.contains(name))
    }
}

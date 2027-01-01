//! A fake [`BundleTools`] for tests.

use super::Changes;
use crate::system::SystemError;
use crate::system::bundle_tools::{BundleTools, VendorSource};
use std::fs::File;

/// A server with the network, whose rebuild and vendoring work.
#[derive(Debug, Default)]
pub struct FakeBundleTools {
    /// The changes made, as `vendor <folder>` and `rebuild`.
    pub changes: Changes,
    /// Whether the network is missing.
    pub is_offline: bool,
    /// Whether the rebuild fails.
    pub is_rebuild_failing: bool,
}

impl BundleTools for FakeBundleTools {
    fn is_online(&self) -> Result<bool, SystemError> {
        Ok(!self.is_offline)
    }

    fn vendor(&self, folder: &str, _source: &VendorSource) -> Result<Option<String>, SystemError> {
        self.changes.record(format!("vendor {folder}"));
        Ok(None)
    }

    fn rebuild(&self, _lock: Option<&File>) -> Result<bool, SystemError> {
        self.changes.record("rebuild".to_string());
        Ok(!self.is_rebuild_failing)
    }
}

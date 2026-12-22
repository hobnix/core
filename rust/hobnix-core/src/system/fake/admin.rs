//! A fake of what the admin chores read: what a test puts in is what it gets.

use crate::system::admin::Admin;

/// The fake [`Admin`].
#[derive(Debug, Clone, Default)]
pub struct FakeAdmin {
    /// A push address is set.
    pub has_push_address: bool,
    /// The text of `bulk-type`; empty is `zfs`.
    pub bulk_type: String,
    /// A disk is mounted on the upload cache.
    pub is_cache_mounted: bool,
    /// A fan controller is there.
    pub has_fan_controller: bool,
}

impl Admin for FakeAdmin {
    fn has_push_address(&self) -> bool {
        self.has_push_address
    }

    fn bulk_type(&self) -> String {
        if self.bulk_type.is_empty() {
            "zfs".to_string()
        } else {
            self.bulk_type.clone()
        }
    }

    fn is_cache_mounted(&self) -> bool {
        self.is_cache_mounted
    }

    fn has_fan_controller(&self) -> bool {
        self.has_fan_controller
    }
}

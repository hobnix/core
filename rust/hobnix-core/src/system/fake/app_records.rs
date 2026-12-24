//! A fake of the records of the apps: the files are a map.

use crate::system::AppRecords;
use crate::system::error::SystemError;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The fake [`AppRecords`].
#[derive(Debug, Clone, Default)]
pub struct FakeAppRecords {
    /// The records by instance.
    pub records: Arc<Mutex<BTreeMap<String, String>>>,
}

impl FakeAppRecords {
    /// The text of a record now.
    ///
    /// # Panics
    /// When the lock is poisoned (a test failed).
    #[must_use]
    pub fn text_of(&self, instance: &str) -> Option<String> {
        self.records
            .lock()
            .expect("the records")
            .get(instance)
            .cloned()
    }
}

impl AppRecords for FakeAppRecords {
    fn record_text(&self, instance: &str) -> Result<Option<String>, SystemError> {
        Ok(self.text_of(instance))
    }

    fn has_record(&self, instance: &str) -> Result<bool, SystemError> {
        Ok(self.text_of(instance).is_some())
    }
}

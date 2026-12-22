//! A fake of the state database: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::state_db::{DiskState, StateDb};
use std::collections::BTreeMap;

/// The fake [`StateDb`].
#[derive(Debug, Clone, Default)]
pub struct FakeStateDb {
    /// What the database holds; None while there is no file.
    pub state: Option<DiskState>,
    /// The day of an epoch second, by second; a second that is not here is `1970-01-01`.
    pub days: BTreeMap<i64, String>,
}

impl StateDb for FakeStateDb {
    fn disk_state(&self) -> Result<Option<DiskState>, SystemError> {
        Ok(self.state.clone())
    }

    fn local_day(&self, epoch: i64) -> Result<String, SystemError> {
        Ok(self
            .days
            .get(&epoch)
            .cloned()
            .unwrap_or_else(|| "1970-01-01".to_string()))
    }
}

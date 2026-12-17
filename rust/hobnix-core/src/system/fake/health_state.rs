//! A fake of the state of the health check: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::health_state::HealthState;

/// The fake [`HealthState`].
#[derive(Debug, Clone, Default)]
pub struct FakeHealthState {
    /// The text of the list of acknowledgements; None when there is none.
    pub acknowledgements: Option<String>,
    /// Seconds since 1970.
    pub now: u64,
}

impl HealthState for FakeHealthState {
    fn acknowledgements_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.acknowledgements.clone())
    }

    fn now_seconds(&self) -> Result<u64, SystemError> {
        Ok(self.now)
    }
}

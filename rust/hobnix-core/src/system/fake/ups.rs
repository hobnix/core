//! A fake of the UPS: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::ups::Ups;

/// The fake [`Ups`].
#[derive(Debug, Clone, Default)]
pub struct FakeUps {
    /// The text of the settings file; None when no UPS is set up.
    pub settings: Option<String>,
    /// What `upsc` prints; None when it fails.
    pub variables: Option<String>,
}

impl Ups for FakeUps {
    fn settings_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.settings.clone())
    }

    fn variables(&self, _name: &str) -> Result<Option<String>, SystemError> {
        Ok(self.variables.clone())
    }
}

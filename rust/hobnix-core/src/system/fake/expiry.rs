//! A fake of the list of expiry dates: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::expiry::Expiry;

/// The fake [`Expiry`].
#[derive(Debug, Clone, Default)]
pub struct FakeExpiry {
    /// The text of the list file; None when there is none.
    pub text: Option<String>,
    /// Today as `YYYY-MM-DD`; None when it cannot be told.
    pub today: Option<String>,
}

impl Expiry for FakeExpiry {
    fn list_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.text.clone())
    }

    fn today(&self) -> Result<Option<String>, SystemError> {
        Ok(self.today.clone())
    }
}

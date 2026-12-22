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
    /// The change calls.
    pub changes: crate::system::fake::Changes,
}

impl Expiry for FakeExpiry {
    fn list_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.text.clone())
    }

    fn script_path(&self) -> Result<String, SystemError> {
        Ok("/scripts/expiry.sh".to_string())
    }

    fn set_entry(&self, name: &str, date: &str, how: &str) -> Result<(), SystemError> {
        self.changes
            .record(format!("set_entry {name} {date} {how}"));
        Ok(())
    }

    fn remove_entry(&self, name: &str) -> Result<bool, SystemError> {
        self.changes.record(format!("remove_entry {name}"));
        Ok(true)
    }

    fn today(&self) -> Result<Option<String>, SystemError> {
        Ok(self.today.clone())
    }
}

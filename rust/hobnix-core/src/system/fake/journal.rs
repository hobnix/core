//! A fake of the journal: it notes the arguments it was asked with and prints what a test put in.

use crate::system::error::SystemError;
use crate::system::journal::Journal;
use std::sync::{Arc, Mutex, PoisonError};

/// The fake [`Journal`].
#[derive(Debug, Clone, Default)]
pub struct FakeJournal {
    /// What `journalctl` prints.
    pub text: String,
    asked: Arc<Mutex<Vec<Vec<String>>>>,
}

impl FakeJournal {
    /// A journal that prints `text`.
    pub fn printing(text: &str) -> FakeJournal {
        FakeJournal {
            text: text.to_string(),
            ..FakeJournal::default()
        }
    }

    /// The arguments of each call so far, in order.
    pub fn asked(&self) -> Vec<Vec<String>> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Journal for FakeJournal {
    fn printed(&self, arguments: &[String]) -> Result<String, SystemError> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(arguments.to_vec());
        Ok(self.text.clone())
    }
}

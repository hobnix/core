//! A router that answers from memory.

use crate::system::{SystemError, Unifi, UnifiAnswer, UnifiFile, UnifiList};
use std::collections::BTreeMap;

/// The answers of a test.
#[derive(Debug)]
pub struct FakeUnifi {
    /// What is kept of the connection.
    pub file: UnifiFile,
    /// The answer for a list, by its path; a list without one answers that nothing is set up.
    pub lists: BTreeMap<&'static str, UnifiAnswer>,
}

impl Default for FakeUnifi {
    fn default() -> FakeUnifi {
        FakeUnifi {
            file: UnifiFile::Absent,
            lists: BTreeMap::new(),
        }
    }
}

impl Unifi for FakeUnifi {
    fn file(&self) -> UnifiFile {
        self.file
    }

    fn list(&self, list: UnifiList) -> Result<UnifiAnswer, SystemError> {
        let answer = self.lists.get(list.path()).cloned();
        Ok(answer.unwrap_or(UnifiAnswer::NotSetUp))
    }
}

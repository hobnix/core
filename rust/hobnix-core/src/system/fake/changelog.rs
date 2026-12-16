//! A fake of the changelog: what a test puts in is what it gets.

use crate::system::changelog::Changelog;
use crate::system::error::SystemError;
use std::collections::BTreeMap;

/// The fake [`Changelog`].
#[derive(Debug, Clone, Default)]
pub struct FakeChangelog {
    /// The entry files by name; None is a file that cannot be read.
    pub entries: BTreeMap<String, Option<String>>,
    /// The guides by name (`docs/<name>.md`).
    pub guides: BTreeMap<String, String>,
}

impl Changelog for FakeChangelog {
    fn entry_names(&self) -> Result<Vec<String>, SystemError> {
        Ok(self.entries.keys().cloned().collect())
    }

    fn entry_text(&self, name: &str) -> Result<Option<String>, SystemError> {
        Ok(self.entries.get(name).cloned().flatten())
    }

    fn guide_text(&self, name: &str) -> Result<Option<String>, SystemError> {
        Ok(self.guides.get(name).cloned())
    }
}

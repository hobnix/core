//! A fake of the sources of the Overview: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::status_reads::{StatusRead, StatusReads};
use std::collections::BTreeMap;

/// The fake [`StatusReads`].
#[derive(Debug, Clone, Default)]
pub struct FakeStatusReads {
    /// What each source prints.
    pub printed: BTreeMap<StatusRead, String>,
    /// The text of `backup.state`.
    pub backup_state: Option<String>,
    /// Whether the marker of a locked boot is there.
    pub locked_marker: bool,
    /// Whether the configuration of `SnapRAID` has a parity line.
    pub parity_line: bool,
    /// The first line of `.hobnix-version`.
    pub kept_version: Option<String>,
}

impl StatusReads for FakeStatusReads {
    fn print(&self, read: StatusRead) -> Result<String, SystemError> {
        Ok(self.printed.get(&read).cloned().unwrap_or_default())
    }

    fn backup_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.backup_state.clone())
    }

    fn is_locked_marker_there(&self) -> Result<bool, SystemError> {
        Ok(self.locked_marker)
    }

    fn has_parity_line(&self) -> Result<bool, SystemError> {
        Ok(self.parity_line)
    }

    fn kept_version(&self) -> Result<Option<String>, SystemError> {
        Ok(self.kept_version.clone())
    }
}

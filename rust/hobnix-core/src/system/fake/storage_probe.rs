//! A fake of the questions about storage: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::storage_probe::{ProbeAnswer, SnapraidFiles, StorageProbe, Tool};
use std::collections::{BTreeMap, BTreeSet};

/// The fake [`StorageProbe`].
#[derive(Debug, Clone, Default)]
pub struct FakeStorageProbe {
    /// The tools that are installed.
    pub installed: BTreeSet<Tool>,
    /// What a call prints, by the tool and its arguments joined with spaces (`zpool list -H -o name`).
    pub answers: BTreeMap<String, ProbeAnswer>,
    /// What `manage-pool.sh bulk --members` prints.
    pub members: String,
    /// The files of the `SnapRAID` pool.
    pub snapraid: SnapraidFiles,
}

impl FakeStorageProbe {
    /// The key of a call in [`FakeStorageProbe::answers`].
    #[must_use]
    pub fn key(tool: Tool, args: &[&str]) -> String {
        let mut key = format!("{tool:?}").to_lowercase();
        for arg in args {
            key.push(' ');
            key.push_str(arg);
        }
        key
    }
}

impl StorageProbe for FakeStorageProbe {
    fn is_installed(&self, tool: Tool) -> Result<bool, SystemError> {
        Ok(self.installed.contains(&tool))
    }

    fn ask(&self, tool: Tool, args: &[&str]) -> Result<Option<ProbeAnswer>, SystemError> {
        if !self.installed.contains(&tool) {
            return Ok(None);
        }
        Ok(self
            .answers
            .get(&FakeStorageProbe::key(tool, args))
            .cloned())
    }

    fn bulk_members(&self) -> Result<String, SystemError> {
        Ok(self.members.clone())
    }

    fn snapraid_files(&self) -> Result<SnapraidFiles, SystemError> {
        Ok(self.snapraid.clone())
    }
}

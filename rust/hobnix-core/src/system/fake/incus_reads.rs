//! A fake of the profiles and snapshots of Incus: what a test puts in is what it gets.

use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::{IncusReads, Profile, Snapshot};
use std::collections::BTreeMap;

/// The fake [`IncusReads`].
#[derive(Debug, Clone, Default)]
pub struct FakeIncusReads {
    /// The profiles, in the order Incus lists them.
    pub profiles: Vec<Profile>,
    /// The snapshots of each instance; an instance that is not here does not exist.
    pub snapshots: BTreeMap<String, Vec<Snapshot>>,
    /// When set, every read fails this way.
    pub failure: Option<SystemErrorKind>,
}

impl IncusReads for FakeIncusReads {
    fn profiles(&self) -> Result<Vec<Profile>, SystemError> {
        match self.failure {
            Some(kind) => Err(SystemError::new(
                SystemName::Incus,
                "query",
                "/1.0/profiles",
                kind,
            )),
            None => Ok(self.profiles.clone()),
        }
    }

    fn snapshots(&self, name: &str) -> Result<Vec<Snapshot>, SystemError> {
        let failed = |kind| {
            SystemError::new(
                SystemName::Incus,
                "query",
                format!("/1.0/instances/{name}/snapshots"),
                kind,
            )
        };
        if let Some(kind) = self.failure {
            return Err(failed(kind));
        }
        self.snapshots
            .get(name)
            .cloned()
            .ok_or_else(|| failed(SystemErrorKind::Exited(Some(1))))
    }
}

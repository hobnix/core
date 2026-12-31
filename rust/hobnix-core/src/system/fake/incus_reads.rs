//! A fake of the profiles and snapshots of Incus: what a test puts in is what it gets.

use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::{Graphics, IncusReads, Profile, Snapshot};
use std::collections::BTreeMap;

/// The fake [`IncusReads`].
#[derive(Debug, Clone, Default)]
pub struct FakeIncusReads {
    /// The profiles, in the order Incus lists them.
    pub profiles: Vec<Profile>,
    /// The snapshots of each instance; an instance that is not here does not exist.
    pub snapshots: BTreeMap<String, Vec<Snapshot>>,
    /// The pool of the root disk of the default profile.
    pub root_pool: Option<String>,
    /// The graphics cards.
    pub graphics: Option<Graphics>,
    /// When set, every read fails this way.
    pub failure: Option<SystemErrorKind>,
}

impl IncusReads for FakeIncusReads {
    fn default_root_pool(&self) -> Result<Option<String>, SystemError> {
        match self.failure {
            Some(kind) => Err(SystemError::new(
                SystemName::Incus,
                "query",
                "/1.0/profiles/default",
                kind,
            )),
            None => Ok(self.root_pool.clone()),
        }
    }

    fn graphics(&self) -> Result<Option<Graphics>, SystemError> {
        match self.failure {
            Some(kind) => Err(SystemError::new(
                SystemName::Incus,
                "query",
                "/1.0/resources",
                kind,
            )),
            None => Ok(self.graphics),
        }
    }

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

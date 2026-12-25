//! A fake of restic: the answers a test puts in are given back as they are.

use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::restic_read::ResticRead;
use std::collections::BTreeMap;
use std::path::Path;

/// The fake [`ResticRead`]. It only reads, so it records nothing; `failing` makes all calls end with an exit code.
#[derive(Debug, Clone, Default)]
pub struct FakeResticRead {
    /// The answer of `snapshots`.
    pub snapshots: Vec<u8>,
    /// The answer of `find`.
    pub find: Vec<u8>,
    /// The answer of `ls`, by snapshot and path; a path that is not in the map is not in the snapshot (restic answers with nothing).
    pub ls: BTreeMap<(String, String), Vec<u8>>,
    /// The answer of `ls --json`.
    pub ls_json: Vec<u8>,
    /// The answer of `stats --mode raw-data`.
    pub stats: Vec<u8>,
    /// The answer of `stats --mode restore-size`.
    pub restore_size: Vec<u8>,
    /// Whether restic ends with an error.
    pub failing: bool,
}

impl FakeResticRead {
    fn answer(&self, action: &'static str, bytes: &[u8]) -> Result<Vec<u8>, SystemError> {
        if self.failing {
            return Err(SystemError::new(
                SystemName::Volumes,
                action,
                "restic",
                SystemErrorKind::Exited(Some(1)),
            ));
        }
        Ok(bytes.to_vec())
    }
}

impl ResticRead for FakeResticRead {
    fn snapshots(&self, _: &Path, _: &Path, _: Option<&str>) -> Result<Vec<u8>, SystemError> {
        self.answer("list snapshots with", &self.snapshots)
    }

    fn find(&self, _: &Path, _: &Path, _: &str) -> Result<Vec<u8>, SystemError> {
        self.answer("search with", &self.find)
    }

    fn ls(
        &self,
        _: &Path,
        _: &Path,
        snapshot: &str,
        _: Option<&str>,
        path: &str,
    ) -> Result<Vec<u8>, SystemError> {
        let key = (snapshot.to_string(), path.to_string());
        let empty = Vec::new();
        self.answer("list files with", self.ls.get(&key).unwrap_or(&empty))
    }

    fn ls_json(
        &self,
        _: &Path,
        _: &Path,
        _: &str,
        _: Option<&str>,
    ) -> Result<Vec<u8>, SystemError> {
        self.answer("list files with", &self.ls_json)
    }

    fn raw_data_stats(&self, _: &Path, _: &Path) -> Result<Vec<u8>, SystemError> {
        self.answer("measure with", &self.stats)
    }

    fn restore_size_stats(&self, _: &Path, _: &Path, _: &str) -> Result<Vec<u8>, SystemError> {
        self.answer("measure with", &self.restore_size)
    }
}

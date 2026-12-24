//! A fake of restic: the answers a test puts in are given back as they are.

use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::restic_read::ResticRead;
use std::path::Path;

/// The fake [`ResticRead`]. It only reads, so it records nothing; `failing` makes all calls end with an exit code.
#[derive(Debug, Clone, Default)]
pub struct FakeResticRead {
    /// The answer of `snapshots`.
    pub snapshots: Vec<u8>,
    /// The answer of `find`.
    pub find: Vec<u8>,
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

    fn raw_data_stats(&self, _: &Path, _: &Path) -> Result<Vec<u8>, SystemError> {
        self.answer("measure with", &self.stats)
    }

    fn restore_size_stats(&self, _: &Path, _: &Path, _: &str) -> Result<Vec<u8>, SystemError> {
        self.answer("measure with", &self.restore_size)
    }
}

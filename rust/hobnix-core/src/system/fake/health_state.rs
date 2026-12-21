//! A fake of the state of the health check: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::health_state::{HealthState, MarkerFile, MitigationMarks};

/// The fake [`HealthState`].
#[derive(Debug, Clone, Default)]
pub struct FakeHealthState {
    /// The text of the list of acknowledgements; None when there is none.
    pub acknowledgements: Option<String>,
    /// Seconds since 1970.
    pub now: u64,
    /// Whether the storage is locked.
    pub is_locked: bool,
    /// The text of `backup.state`; None when there is none.
    pub backup_state: Option<String>,
    /// The text of `health-since`; None when there is none.
    pub since: Option<String>,
    /// Whether the file of the times may be written.
    pub since_is_writable: bool,
    /// The change calls.
    pub changes: crate::system::fake::Changes,
    /// The marker files of the mitigation.
    pub marks: MitigationMarks,
    /// The text of `last-rebuild-rev`.
    pub last_rebuild: Option<String>,
    /// The text of `selftest.state`; None when there is none.
    pub selftest_state: Option<String>,
    /// The files of the folder of detached disks.
    pub detached: Vec<MarkerFile>,
    /// The files of the folder of recoveries.
    pub recovering: Vec<MarkerFile>,
    /// The temporary disks that are mounted.
    pub temp: Vec<MarkerFile>,
    /// The services that failed.
    pub failed: Vec<String>,
}

impl HealthState for FakeHealthState {
    fn acknowledgements_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.acknowledgements.clone())
    }

    fn now_seconds(&self) -> Result<u64, SystemError> {
        Ok(self.now)
    }

    fn check_seconds(&self) -> Result<i64, SystemError> {
        Ok(i64::try_from(self.now).unwrap_or(i64::MAX))
    }

    fn is_storage_locked(&self) -> Result<bool, SystemError> {
        Ok(self.is_locked)
    }

    fn since_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.since.clone())
    }

    fn since_writable(&self) -> Result<bool, SystemError> {
        self.changes.record("since_writable".to_string());
        Ok(self.since_is_writable)
    }

    fn write_since(&self, text: &str) -> Result<(), SystemError> {
        self.changes
            .record(format!("write_since {}", text.replace('\n', "|")));
        Ok(())
    }

    fn mitigation_marks(&self) -> Result<MitigationMarks, SystemError> {
        Ok(self.marks.clone())
    }

    fn last_rebuild_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.last_rebuild.clone())
    }

    fn backup_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.backup_state.clone())
    }

    fn selftest_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.selftest_state.clone())
    }

    fn detached_files(&self) -> Result<Vec<MarkerFile>, SystemError> {
        Ok(self.detached.clone())
    }

    fn recovery_files(&self) -> Result<Vec<MarkerFile>, SystemError> {
        Ok(self.recovering.clone())
    }

    fn temp_disks(&self) -> Result<Vec<MarkerFile>, SystemError> {
        Ok(self.temp.clone())
    }

    fn failed_services(&self) -> Result<Vec<String>, SystemError> {
        Ok(self.failed.clone())
    }
}

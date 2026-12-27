//! A fake of the state of the health check: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::health_state::{HealthState, MarkerFile, MitigationMarks};

/// Whether a file of the fake may be written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FakeAccess {
    /// Writing is refused.
    #[default]
    ReadOnly,
    /// Writing works.
    Writable,
}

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
    /// Whether the list of acknowledgements may be written.
    pub acks_is_writable: bool,
    /// Who is acting.
    pub actor: String,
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
    /// The text of `health.state`; None when there is none.
    pub message_state: Option<String>,
    /// What `hostname` prints.
    pub host_name: String,
    /// Whether `health.state` may be written.
    pub message_state_access: FakeAccess,
}

impl HealthState for FakeHealthState {
    fn acknowledgements_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.acknowledgements.clone())
    }

    fn message_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(self.message_state.clone())
    }

    fn message_state_writable(&self) -> Result<bool, SystemError> {
        Ok(self.message_state_access == FakeAccess::Writable)
    }

    fn write_message_state(&self, text: &str) -> Result<(), SystemError> {
        self.changes
            .record(format!("write_message_state {}", text.replace('\n', "|")));
        Ok(())
    }

    fn write_metrics(&self, problems: usize, now: i64) -> Result<(), SystemError> {
        self.changes
            .record(format!("write_metrics {problems} {now}"));
        Ok(())
    }

    fn host_name(&self) -> Result<String, SystemError> {
        Ok(self.host_name.clone())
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

    fn acks_writable(&self) -> Result<bool, SystemError> {
        self.changes.record("acks_writable".to_string());
        Ok(self.acks_is_writable)
    }

    fn append_ack(&self, line: &str) -> Result<bool, SystemError> {
        self.changes
            .record(format!("append_ack {}", line.replace('\t', "|").trim_end()));
        Ok(true)
    }

    fn replace_acks(&self, text: &str) -> Result<bool, SystemError> {
        self.changes
            .record(format!("replace_acks {}", text.replace('\n', "/")));
        Ok(true)
    }

    fn lift_pause(&self) -> Result<(), SystemError> {
        self.changes.record("lift_pause".to_string());
        Ok(())
    }

    fn actor(&self) -> Result<String, SystemError> {
        Ok(self.actor.clone())
    }

    fn ack_script_path(&self) -> Result<String, SystemError> {
        Ok("/scripts/health-ack.sh".to_string())
    }

    fn acks_path(&self) -> Result<String, SystemError> {
        Ok("/var/lib/hs/health-ack".to_string())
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

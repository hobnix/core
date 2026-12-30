//! What the checks of the health check ask of the state files and the machine (the trait), read only except for the changes of the
//! acknowledgements and of the file of the times.

use super::MitigationMarks;
use super::SystemError;
use std::fmt;

/// The state of the health check.
pub trait HealthState: fmt::Debug + Send + Sync {
    /// Read. The text of the list of acknowledgements; None when it is missing or cannot be read.
    ///
    /// # Errors
    /// None today.
    fn acknowledgements_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. Seconds since 1970 (`date +%s`).
    ///
    /// # Errors
    /// None today.
    fn now_seconds(&self) -> Result<u64, SystemError>;

    /// Read. The time the checks count from: `HS_NOW` when it is set (the test knob of scripts/health-check.sh), else [`HealthState::now_seconds`].
    ///
    /// # Errors
    /// None today.
    fn check_seconds(&self) -> Result<i64, SystemError>;

    /// Read. Whether the marker `storage-locked` is in the runtime folder: encrypted storage waits for its passphrase.
    ///
    /// # Errors
    /// None today.
    fn is_storage_locked(&self) -> Result<bool, SystemError>;

    /// Read. The text of the state of the last backup (`backup.state`); None when there is no such file.
    ///
    /// # Errors
    /// None today.
    fn backup_state_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of the file that says since when each problem is open (`health-since`: key and the epoch of the first run that saw it);
    /// None when there is none.
    ///
    /// # Errors
    /// None today.
    fn since_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of the file that names the revision the last rebuild switched to (`last-rebuild-rev`); None when there is no such file.
    ///
    /// # Errors
    /// None today.
    fn last_rebuild_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of the state of the disk self-tests (`selftest.state`); None when there is no such file.
    ///
    /// # Errors
    /// None today.
    fn selftest_state_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. The files in the folder of the disks taken out by hand (`detached`), by name in the order of the bytes, with what is in them.
    ///
    /// # Errors
    /// None today.
    fn detached_files(&self) -> Result<Vec<MarkerFile>, SystemError>;

    /// Read. The files in the folder of the recoveries (`recovering`), by name in the order of the bytes, with when each was last changed.
    ///
    /// # Errors
    /// None today.
    fn recovery_files(&self) -> Result<Vec<MarkerFile>, SystemError>;

    /// Read. The folders in the folder of temporary disks (`/mnt/temp`) that have a disk mounted on them, by name in the order of the bytes,
    /// each with what is in its `temp-<name>.since` file in the runtime folder (empty when there is none).
    ///
    /// # Errors
    /// None today.
    fn temp_disks(&self) -> Result<Vec<MarkerFile>, SystemError>;

    /// Read. The marker files of the automatic mitigation (the pause of the bulk jobs, the freeze of the apps, the backup that was started).
    ///
    /// # Errors
    /// None today.
    fn mitigation_marks(&self) -> Result<MitigationMarks, SystemError>;

    /// Change. `can_write` of scripts/health-ack.sh: makes the folder of the list of acknowledgements and says whether the list may be written.
    ///
    /// # Errors
    /// None today.
    fn acks_writable(&self) -> Result<bool, SystemError>;

    /// Change. Appends one line to the list of acknowledgements (`>>`); false when that fails.
    ///
    /// # Errors
    /// None today.
    fn append_ack(&self, line: &str) -> Result<bool, SystemError>;

    /// Change. Replaces the list of acknowledgements with `text` through `<list>.tmp` and a rename; false when that fails.
    ///
    /// # Errors
    /// None today.
    fn replace_acks(&self, text: &str) -> Result<bool, SystemError>;

    /// Change. Takes the pause of the bulk jobs away (`rm -f`).
    ///
    /// # Errors
    /// None today.
    fn lift_pause(&self) -> Result<(), SystemError>;

    /// Read. Who is acting, as the acknowledgements and the events name them (`who_am_i`).
    ///
    /// # Errors
    /// None today.
    fn actor(&self) -> Result<String, SystemError>;

    /// Read. The path of the script that keeps the acknowledgements (`HS_HEALTH_ACK`, else `health-ack.sh` of the scripts folder), as the plan
    /// names it in its command line.
    ///
    /// # Errors
    /// None today.
    fn ack_script_path(&self) -> Result<String, SystemError>;

    /// Read. Where the list of acknowledgements is, as the messages of the script name it.
    ///
    /// # Errors
    /// None today.
    fn acks_path(&self) -> Result<String, SystemError>;

    /// Change. Makes the folder of the file of the times and says whether the file may be written (`mkdir -p`, `[ -w ]`): a run that cannot write
    /// it leaves the times, the events of new and resolved problems and the memory of the channels told as they are.
    ///
    /// # Errors
    /// None today.
    fn since_writable(&self) -> Result<bool, SystemError>;

    /// Change. Replaces the file of the times with `text` at once (a staged file, then a rename); when that fails the file stays as it was.
    ///
    /// # Errors
    /// None today.
    fn write_since(&self, text: &str) -> Result<(), SystemError>;

    /// Read. The text of the state of the last message (`health.state`, `HS_HEALTH_STATE`): the time of the last message and then the keys it
    /// listed; None when there is no such file.
    ///
    /// # Errors
    /// None today.
    fn message_state_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. Whether `health.state` can be written: its folder can be made and written to.
    ///
    /// # Errors
    /// None today.
    fn message_state_writable(&self) -> Result<bool, SystemError>;

    /// Change. Writes `health.state` over, as the script's redirect does (the file keeps its owner and mode).
    ///
    /// # Errors
    /// The file cannot be written.
    fn write_message_state(&self, text: &str) -> Result<(), SystemError>;

    /// Change. Writes the numbers for Prometheus (`hs.prom` in the folder of the metrics) when that folder can be written: the problems counted, the
    /// time of the check and, where they exist, the last sync of the parity and the uploads waiting in the cache. A dry run does so too.
    ///
    /// # Errors
    /// None today.
    fn write_metrics(&self, problems: usize, now: i64) -> Result<(), SystemError>;

    /// Read. What `hostname` prints, without its trailing newlines; empty when it cannot run.
    ///
    /// # Errors
    /// None today.
    fn host_name(&self) -> Result<String, SystemError>;

    /// Read. The services that have failed among the scheduled jobs of Hobnix (`hs-*.service`), the ZFS import and scrub services and those
    /// the shares, containers, apps and the gateway depend on (`bulk-mount`, `samba-smbd`, `docker`, `incus`, `traefik`), in that order, a name twice when two lists name it. Nothing without
    /// `systemctl`.
    ///
    /// # Errors
    /// None today.
    fn failed_services(&self) -> Result<Vec<String>, SystemError>;
}

/// A file of a folder of markers, as a check reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerFile {
    /// The file name.
    pub name: String,
    /// What is in it up to the first 4096 bytes, without trailing newlines (`$(cat file)`); empty when it cannot be read.
    pub text: String,
    /// When it was last changed, in seconds since 1970 (`stat -c %Y`); None when that cannot be told.
    pub changed: Option<i64>,
}

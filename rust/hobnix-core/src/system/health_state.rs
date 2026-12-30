//! The state files of the health check, read only (ADR 0036 SA1): `/var/lib/hs/health-ack`, the list of problems somebody acknowledged
//! (`hs health ack`), and the clock that decides when an acknowledgement has ended. `health.state` and `health-since` follow with the checks.

mod acks;
mod contract;
mod marks;
mod metrics;
mod since;
mod tools;

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::program::Program;
use super::writable::is_writable;
use acks::AckWriter;
pub use contract::{HealthState, MarkerFile};
use marks::MarkPaths;
pub use marks::MitigationMarks;
use metrics::MetricPaths;
use since::SinceFile;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A marker file holds a number; a longer file is not read further.
const MARKER_LIMIT: usize = 4096;

const DEFAULT_ACK_FILE: &str = "/var/lib/hs/health-ack";
/// The list is a few lines; a file larger than this is not read.
const FILE_LIMIT: u64 = 4 << 20;

/// The [`HealthState`] of this machine.
#[derive(Debug)]
pub(crate) struct HealthFiles {
    acknowledgements: PathBuf,
    run_folder: PathBuf,
    backup_state: PathBuf,
    selftest_state: PathBuf,
    last_rebuild: PathBuf,
    since: SinceFile,
    message_state: PathBuf,
    metrics: MetricPaths,
    df: Option<Program>,
    hostname: Option<Program>,
    marks: MarkPaths,
    ack_writer: AckWriter,
    detached_folder: PathBuf,
    recovery_folder: PathBuf,
    temp_folder: PathBuf,
    mountpoint: Option<Program>,
    systemctl: Option<Program>,
    search_path: OsString,
    now: Option<i64>,
}

impl HealthFiles {
    /// `HS_ACK_FILE`, `HS_RUN_DIR`, `HS_BACKUP_STATE`, `HS_SELFTEST_STATE`, `HS_RECOVER_DIR` and `HS_NOW` are the test knobs of the scripts.
    pub(crate) fn new(config: &Config) -> HealthFiles {
        let state = config.state_folder();
        let acknowledgements =
            PathBuf::from(config.filled("HS_ACK_FILE").unwrap_or(DEFAULT_ACK_FILE));
        let marks = MarkPaths::new(config);
        let ack_writer = AckWriter::new(
            config,
            acknowledgements.clone(),
            marks.pause_path().to_path_buf(),
        );
        HealthFiles {
            // `${HS_SINCE_FILE:-$(dirname "$ack_file")/health-since}`
            since: SinceFile::new(config.filled("HS_SINCE_FILE").map_or_else(
                || {
                    acknowledgements
                        .parent()
                        .map_or_else(PathBuf::new, Path::to_path_buf)
                        .join("health-since")
                },
                PathBuf::from,
            )),
            message_state: PathBuf::from(
                config
                    .filled("HS_HEALTH_STATE")
                    .unwrap_or("/var/lib/hs/health.state"),
            ),
            hostname: config.program("hostname"),
            df: config.program("df"),
            metrics: MetricPaths::new(config),
            acknowledgements,
            run_folder: PathBuf::from(config.filled("HS_RUN_DIR").unwrap_or("/run/hs")),
            backup_state: PathBuf::from(
                config
                    .filled("HS_BACKUP_STATE")
                    .unwrap_or("/var/lib/hs/backup.state"),
            ),
            selftest_state: PathBuf::from(
                config
                    .filled("HS_SELFTEST_STATE")
                    .unwrap_or("/var/lib/hs/selftest.state"),
            ),
            last_rebuild: state.join("last-rebuild-rev"),
            ack_writer,
            marks,
            detached_folder: state.join("detached"),
            recovery_folder: config
                .filled("HS_RECOVER_DIR")
                .map_or_else(|| state.join("recovering"), PathBuf::from),
            temp_folder: PathBuf::from(config.filled("HS_TEMP_ROOT").unwrap_or("/mnt/temp")),
            mountpoint: config.program("mountpoint"),
            systemctl: config.program("systemctl"),
            search_path: config.search_path().to_os_string(),
            now: config.filled("HS_NOW").and_then(|text| text.parse().ok()),
        }
    }
}

impl HealthState for HealthFiles {
    fn acknowledgements_text(&self) -> Result<Option<String>, SystemError> {
        let Ok(file) = fs::File::open(&self.acknowledgements) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        let read =
            std::io::Read::read_to_end(&mut std::io::Read::take(file, FILE_LIMIT), &mut bytes);
        Ok(read
            .ok()
            .map(|_| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn now_seconds(&self) -> Result<u64, SystemError> {
        Ok(SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()))
    }

    fn check_seconds(&self) -> Result<i64, SystemError> {
        match self.now {
            Some(now) => Ok(now),
            None => Ok(i64::try_from(self.now_seconds()?).unwrap_or(i64::MAX)),
        }
    }

    fn is_storage_locked(&self) -> Result<bool, SystemError> {
        // `[ -e file ]`
        Ok(fs::metadata(self.run_folder.join("storage-locked")).is_ok())
    }

    fn backup_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(regular_file_text(&self.backup_state))
    }

    fn since_text(&self) -> Result<Option<String>, SystemError> {
        Ok(regular_file_text(self.since.path()))
    }

    fn acks_writable(&self) -> Result<bool, SystemError> {
        Ok(self.ack_writer.can_write())
    }

    fn append_ack(&self, line: &str) -> Result<bool, SystemError> {
        Ok(self.ack_writer.append(line))
    }

    fn replace_acks(&self, text: &str) -> Result<bool, SystemError> {
        Ok(self.ack_writer.replace(text))
    }

    fn lift_pause(&self) -> Result<(), SystemError> {
        self.ack_writer.lift_pause();
        Ok(())
    }

    fn actor(&self) -> Result<String, SystemError> {
        Ok(self.ack_writer.who())
    }

    fn ack_script_path(&self) -> Result<String, SystemError> {
        Ok(self.ack_writer.script().to_string())
    }

    fn acks_path(&self) -> Result<String, SystemError> {
        Ok(self.ack_writer.path().display().to_string())
    }

    fn since_writable(&self) -> Result<bool, SystemError> {
        Ok(self.since.is_writable())
    }

    fn write_since(&self, text: &str) -> Result<(), SystemError> {
        self.since.replace(text);
        Ok(())
    }

    fn message_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(regular_file_text(&self.message_state))
    }

    fn message_state_writable(&self) -> Result<bool, SystemError> {
        let folder = self
            .message_state
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        // a folder that cannot be made is a folder that cannot be written: the check below says so
        drop(fs::create_dir_all(folder));
        Ok(folder.is_dir() && is_writable(folder))
    }

    fn write_message_state(&self, text: &str) -> Result<(), SystemError> {
        fs::write(&self.message_state, text).map_err(|cause| {
            SystemError::new(
                SystemName::Health,
                "write",
                self.message_state.display().to_string(),
                SystemErrorKind::Refused,
            )
            .with_detail(&cause.to_string())
        })
    }

    fn write_metrics(&self, problems: usize, now: i64) -> Result<(), SystemError> {
        self.write_prom(problems, now);
        Ok(())
    }

    fn host_name(&self) -> Result<String, SystemError> {
        Ok(self.hostname_output().unwrap_or_default())
    }

    fn mitigation_marks(&self) -> Result<MitigationMarks, SystemError> {
        Ok(self.marks.read())
    }

    fn last_rebuild_text(&self) -> Result<Option<String>, SystemError> {
        Ok(regular_file_text(&self.last_rebuild))
    }

    fn selftest_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(regular_file_text(&self.selftest_state))
    }

    fn detached_files(&self) -> Result<Vec<MarkerFile>, SystemError> {
        Ok(marker_files(&self.detached_folder))
    }

    fn recovery_files(&self) -> Result<Vec<MarkerFile>, SystemError> {
        Ok(marker_files(&self.recovery_folder))
    }

    fn failed_services(&self) -> Result<Vec<String>, SystemError> {
        if self.systemctl.is_none() {
            return Ok(Vec::new());
        }
        let mut units = self.listed_units(&["hs-*.service"]);
        units.extend(self.listed_units(&["zfs-import-*.service", "zfs-scrub*.service"]));
        units.extend(
            [
                "bulk-mount.service",
                "samba-smbd.service",
                "docker.service",
                "incus.service",
                "traefik.service",
            ]
            .map(String::from),
        );
        Ok(units
            .into_iter()
            .filter(|unit| {
                self.systemctl_output(&["is-failed", "--quiet", unit])
                    .is_some_and(|(_, failed)| failed)
            })
            .collect())
    }

    fn temp_disks(&self) -> Result<Vec<MarkerFile>, SystemError> {
        let Ok(entries) = fs::read_dir(&self.temp_folder) else {
            return Ok(Vec::new());
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|entry| fs::metadata(entry.path()).is_ok_and(|meta| meta.is_dir()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| !name.starts_with('.'))
            .collect();
        names.sort();
        Ok(names
            .into_iter()
            .filter(|name| self.is_mountpoint(&self.temp_folder.join(name)))
            .map(|name| {
                let since = fs::read(self.run_folder.join(format!("temp-{name}.since")))
                    .map(|bytes| {
                        let limited = bytes.get(..MARKER_LIMIT).unwrap_or(&bytes);
                        String::from_utf8_lossy(limited)
                            .trim_end_matches('\n')
                            .to_string()
                    })
                    .unwrap_or_default();
                MarkerFile {
                    name,
                    text: since,
                    changed: None,
                }
            })
            .collect())
    }
}

/// The text of a regular file (`[ -f file ]`, also behind a link); None when it is no file or cannot be read.
fn regular_file_text(path: &Path) -> Option<String> {
    if !fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The regular files of a folder that `for f in folder/*` finds (no name that starts with a dot), in the order of the bytes.
fn marker_files(folder: &Path) -> Vec<MarkerFile> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<MarkerFile> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let path = entry.path();
            let meta = fs::metadata(&path).ok().filter(fs::Metadata::is_file)?;
            (!name.starts_with('.')).then(|| MarkerFile {
                name,
                text: fs::read(&path)
                    .map(|bytes| {
                        let limited = bytes.get(..MARKER_LIMIT).unwrap_or(&bytes);
                        String::from_utf8_lossy(limited)
                            .trim_end_matches('\n')
                            .to_string()
                    })
                    .unwrap_or_default(),
                changed: meta
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok()),
            })
        })
        .collect();
    files.sort_by(|left, right| left.name.cmp(&right.name));
    files
}

//! The state files of the health check, read only (ADR 0036 SA1): `/var/lib/hs/health-ack`, the list of problems somebody acknowledged
//! (`hs health ack`), and the clock that decides when an acknowledgement has ended. `health.state` and `health-since` follow with the checks.

mod marks;

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use marks::MarkPaths;
pub use marks::MitigationMarks;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A marker file holds a number; a longer file is not read further.
const MARKER_LIMIT: usize = 4096;

const DEFAULT_ACK_FILE: &str = "/var/lib/hs/health-ack";
/// The list is a few lines; a file larger than this is not read.
const FILE_LIMIT: u64 = 4 << 20;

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

    /// Read. The services that have failed among the scheduled jobs of Hobnix (`hs-*.service`), the ZFS import and scrub services and the two
    /// the shares depend on (`bulk-mount.service`, `samba-smbd.service`), in that order, a name twice when two lists name it. Nothing without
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

/// The [`HealthState`] of this machine.
#[derive(Debug)]
pub(crate) struct HealthFiles {
    acknowledgements: PathBuf,
    run_folder: PathBuf,
    backup_state: PathBuf,
    selftest_state: PathBuf,
    last_rebuild: PathBuf,
    since: PathBuf,
    marks: MarkPaths,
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
        HealthFiles {
            // `${HS_SINCE_FILE:-$(dirname "$ack_file")/health-since}`
            since: config.filled("HS_SINCE_FILE").map_or_else(
                || {
                    acknowledgements
                        .parent()
                        .map_or_else(PathBuf::new, Path::to_path_buf)
                        .join("health-since")
                },
                PathBuf::from,
            ),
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
            marks: MarkPaths::new(config),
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
        Ok(regular_file_text(&self.since))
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
        units.push("bulk-mount.service".to_string());
        units.push("samba-smbd.service".to_string());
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

impl HealthFiles {
    /// What `systemctl <args>` printed and whether it ended with exit code 0; None when it cannot run.
    fn systemctl_output(&self, args: &[&str]) -> Option<(String, bool)> {
        let call = Call {
            program: self.systemctl.as_ref()?,
            args,
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(Duration::from_secs(10)),
            output_limit: 1 << 20,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Health, "run", "systemctl").ok()?;
        Some((
            String::from_utf8_lossy(&finished.stdout).into_owned(),
            finished.code == Some(0),
        ))
    }

    /// `systemctl list-units --all --plain --no-legend <patterns> | awk '{ print $1 }'`.
    fn listed_units(&self, patterns: &[&str]) -> Vec<String> {
        let mut args = vec!["list-units", "--all", "--plain", "--no-legend"];
        args.extend_from_slice(patterns);
        self.systemctl_output(&args)
            .map(|(text, _)| {
                text.split('\n')
                    .filter_map(|line| line.split_whitespace().next())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `mountpoint -q <folder>/`: whether a disk is mounted on the folder.
    fn is_mountpoint(&self, folder: &Path) -> bool {
        let (Some(program), Some(path)) = (self.mountpoint.as_ref(), folder.to_str()) else {
            return false;
        };
        let with_slash = format!("{path}/");
        let call = Call {
            program,
            args: &["-q", &with_slash],
            search_path: &self.search_path,
            env: &[],
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(Duration::from_secs(10)),
            output_limit: 1 << 10,
            run_as: None,
        };
        process::run(&call, SystemName::Health, "run", "mountpoint")
            .is_ok_and(|finished| finished.code == Some(0))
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

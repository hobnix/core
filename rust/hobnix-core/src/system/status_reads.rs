//! The sources of the facts the Overview shows (ADR 0036 SA1; scripts/overview-status.sh): the encryption status, the state of the two timers, the
//! upload cache, the verdicts and the temperatures of the disks, and the last disk event. Each is a script of its own that is only started and
//! read; nothing is changed. They run as the scripts of `hs sys` reads do: with the environment of this program without what holds a secret,
//! `HS_PLAIN=1` and `HS_LANG=en`.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// What may be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StatusRead {
    /// `unlock.sh --status` (`HS_UNLOCK`).
    Encryption,
    /// `jobs.sh --list` (`HS_JOBS`).
    Jobs,
    /// `share-cache.sh status` (`HS_SHARE_CACHE`).
    Cache,
    /// `disk-health.sh --list` (`HS_DISK_HEALTH`).
    DiskVerdicts,
    /// `monitor.sh --disks` (`HS_MONITOR`).
    Disks,
    /// `python3 state-db.py disk-events 1`: the last disk event.
    LastDiskEvent,
}

/// The sources of the Overview.
pub trait StatusReads: fmt::Debug + Send + Sync {
    /// Read. What the source prints, whatever its exit code is; empty when it cannot run.
    ///
    /// # Errors
    /// None today.
    fn print(&self, read: StatusRead) -> Result<String, SystemError>;

    /// Read. The text of `backup.state` in the state folder (`HS_STATE_DIR`); None when it cannot be read.
    ///
    /// # Errors
    /// None today.
    fn backup_state_text(&self) -> Result<Option<String>, SystemError>;

    /// Read. Whether the marker of a locked boot is there (`HS_LOCKED_MARKER`, else `/run/hs/storage-locked`).
    ///
    /// # Errors
    /// None today.
    fn is_locked_marker_there(&self) -> Result<bool, SystemError>;

    /// Read. Whether the `SnapRAID` configuration has a line that starts with `parity ` (`HS_SNAPRAID_CONF`, else
    /// `/var/lib/snapraid/snapraid.conf`).
    ///
    /// # Errors
    /// None today.
    fn has_parity_line(&self) -> Result<bool, SystemError>;

    /// Read. The first line of `.hobnix-version` of the checkout (`HS_REPO`, else `/etc/nixos`), the version an install without network kept;
    /// None when there is no such file.
    ///
    /// # Errors
    /// None today.
    fn kept_version(&self) -> Result<Option<String>, SystemError>;
}

/// A source that takes longer than this is stopped.
const TIME_LIMIT: Duration = Duration::from_mins(2);
const OUTPUT_LIMIT: usize = 4 << 20;

/// The [`StatusReads`] of this machine.
#[derive(Debug)]
pub(crate) struct StatusScripts {
    bash: Option<Program>,
    python: Option<Program>,
    scripts: Option<PathBuf>,
    overrides: Vec<(StatusRead, PathBuf)>,
    variables: Vec<(String, OsString)>,
    search_path: OsString,
    state_folder: PathBuf,
    locked_marker: PathBuf,
    snapraid_conf: PathBuf,
    repo: PathBuf,
}

/// The test knob that names the script of each source.
const KNOBS: [(StatusRead, &str); 5] = [
    (StatusRead::Encryption, "HS_UNLOCK"),
    (StatusRead::Jobs, "HS_JOBS"),
    (StatusRead::Cache, "HS_SHARE_CACHE"),
    (StatusRead::DiskVerdicts, "HS_DISK_HEALTH"),
    (StatusRead::Disks, "HS_MONITOR"),
];

impl StatusScripts {
    pub(crate) fn new(config: &Config) -> StatusScripts {
        let mut variables = config.script_environment();
        variables.retain(|(name, _)| name != "HS_PLAIN" && name != "HS_LANG");
        variables.push(("HS_PLAIN".to_string(), OsString::from("1")));
        variables.push(("HS_LANG".to_string(), OsString::from("en")));
        StatusScripts {
            bash: config.program("bash"),
            python: config.program("python3"),
            scripts: config.scripts_folder().map(PathBuf::from),
            overrides: KNOBS
                .iter()
                .filter_map(|(read, knob)| {
                    config.filled(knob).map(|path| (*read, PathBuf::from(path)))
                })
                .collect(),
            variables,
            search_path: config.search_path().to_os_string(),
            state_folder: config.state_folder(),
            locked_marker: PathBuf::from(
                config
                    .filled("HS_LOCKED_MARKER")
                    .unwrap_or("/run/hs/storage-locked"),
            ),
            snapraid_conf: PathBuf::from(
                config
                    .filled("HS_SNAPRAID_CONF")
                    .unwrap_or("/var/lib/snapraid/snapraid.conf"),
            ),
            repo: config.repo_folder(),
        }
    }

    fn run(&self, program: &Program, args: &[&str]) -> String {
        let env: Vec<(&str, &OsStr)> = self
            .variables
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_os_str()))
            .collect();
        let call = Call {
            program,
            args,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        process::run(&call, SystemName::Status, "run", "status source")
            .map(|finished| String::from_utf8_lossy(&finished.stdout).into_owned())
            .unwrap_or_default()
    }

    /// The script of a source: the knob, else the file of the scripts folder.
    fn script_of(&self, read: StatusRead, file: &str) -> Option<String> {
        let path = self
            .overrides
            .iter()
            .find(|(candidate, _)| *candidate == read)
            .map(|(_, path)| path.clone())
            .or_else(|| self.scripts.as_ref().map(|folder| folder.join(file)))?;
        path.to_str().map(str::to_string)
    }
}

impl StatusReads for StatusScripts {
    fn print(&self, read: StatusRead) -> Result<String, SystemError> {
        let (file, words): (&str, &[&str]) = match read {
            StatusRead::Encryption => ("unlock.sh", &["--status"]),
            StatusRead::Jobs => ("jobs.sh", &["--list"]),
            StatusRead::Cache => ("share-cache.sh", &["status"]),
            StatusRead::DiskVerdicts => ("disk-health.sh", &["--list"]),
            StatusRead::Disks => ("monitor.sh", &["--disks"]),
            StatusRead::LastDiskEvent => {
                let (Some(python), Some(folder)) = (self.python.as_ref(), self.scripts.as_ref())
                else {
                    return Ok(String::new());
                };
                let Some(script) = folder.join("state-db.py").to_str().map(str::to_string) else {
                    return Ok(String::new());
                };
                return Ok(self.run(python, &[&script, "disk-events", "1"]));
            }
        };
        let (Some(bash), Some(script)) = (self.bash.as_ref(), self.script_of(read, file)) else {
            return Ok(String::new());
        };
        let mut args = vec![script.as_str()];
        args.extend_from_slice(words);
        Ok(self.run(bash, &args))
    }

    fn backup_state_text(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read(self.state_folder.join("backup.state"))
            .ok()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn is_locked_marker_there(&self) -> Result<bool, SystemError> {
        Ok(fs::metadata(&self.locked_marker).is_ok())
    }

    fn has_parity_line(&self) -> Result<bool, SystemError> {
        Ok(fs::read(&self.snapraid_conf).is_ok_and(|bytes| {
            String::from_utf8_lossy(&bytes)
                .split('\n')
                .any(|line| line.starts_with("parity "))
        }))
    }

    fn kept_version(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read(self.repo.join(".hobnix-version"))
            .ok()
            .map(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .split('\n')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            }))
    }
}

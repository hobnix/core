//! The reads of the health check about the disks that other scripts make (ADR 0036 SA1): `monitor.sh --disks`, `disk-health.sh --list`,
//! `state.sh problems`, `live.sh check` and `lib/pkg_slots.py problems`. Each prints one problem per line, key and text; the list of what may be
//! asked is in this file. They run as scripts do for `hs sys` reads: with the environment of this program, without what holds a secret.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use crate::capability::Capabilities;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::Duration;

/// What may be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiskRead {
    /// `monitor.sh --disks`: one row of facts for each disk.
    Monitor,
    /// `disk-health.sh --list`: the verdict of each disk.
    Verdicts,
    /// `state.sh problems`: disks that are missing or getting worse, and a collector that stopped.
    StateProblems,
    /// `live.sh check`: the live state of the web interface.
    LiveState,
    /// `lib/pkg_slots.py problems`: the `[[health]]` checks of the packages that are on.
    Packages,
    /// `lib/pkg_slots.py info`: the info rows of those checks (package, check, title, message), which are no problems.
    PackageInfo,
}

/// The disk reads of the health check.
pub trait DiskReads: fmt::Debug + Send + Sync {
    /// Read. What the script prints, whatever its exit code is; empty when it cannot run.
    ///
    /// # Errors
    /// None today.
    fn print(&self, read: DiskRead) -> Result<String, SystemError>;

    /// Read. Whether this process runs as root (`id -u` is 0).
    ///
    /// # Errors
    /// None today.
    fn is_root(&self) -> Result<bool, SystemError>;

    /// Read. Whether the capability is on (`capability_on`).
    ///
    /// # Errors
    /// None today.
    fn is_capability_on(&self, name: &str) -> Result<bool, SystemError>;
}

/// The [`DiskReads`] of this machine.
#[derive(Debug)]
pub(crate) struct DiskScripts {
    bash: Option<Program>,
    python: Option<Program>,
    scripts: Option<PathBuf>,
    verdicts: Option<PathBuf>,
    variables: Vec<(String, OsString)>,
    search_path: OsString,
    capabilities: Capabilities,
}

const TIME_LIMIT: Duration = Duration::from_mins(5);
const OUTPUT_LIMIT: usize = 4 << 20;

impl DiskScripts {
    pub(crate) fn new(config: &Config) -> DiskScripts {
        let scripts = config.scripts_folder().map(PathBuf::from);
        DiskScripts {
            bash: config.program("bash"),
            python: config.program(config.filled("HS_PYTHON").unwrap_or("python3")),
            verdicts: config
                .filled("HS_DISK_HEALTH")
                .map(PathBuf::from)
                .or_else(|| scripts.as_ref().map(|folder| folder.join("disk-health.sh"))),
            scripts,
            variables: config.script_environment(),
            search_path: config.search_path().to_os_string(),
            capabilities: Capabilities::from_config(config),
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
        process::run(&call, SystemName::Disks, "run", "disk read")
            .map(|finished| String::from_utf8_lossy(&finished.stdout).into_owned())
            .unwrap_or_default()
    }
}

impl DiskScripts {
    /// What a script of bash prints with these words (nothing where there is no bash or no script).
    fn script_output(&self, path: Option<&PathBuf>, words: &[&str]) -> String {
        match (self.bash.as_ref(), path.and_then(|path| path.to_str())) {
            (Some(bash), Some(path)) => {
                let mut args = vec![path];
                args.extend_from_slice(words);
                self.run(bash, &args)
            }
            _ => String::new(),
        }
    }
}

impl DiskReads for DiskScripts {
    fn print(&self, read: DiskRead) -> Result<String, SystemError> {
        let Some(folder) = self.scripts.as_ref() else {
            return Ok(String::new());
        };
        let script = |name: &str| folder.join(name);
        let text = |path: &PathBuf| path.to_str().map(str::to_string);
        Ok(match read {
            DiskRead::Packages | DiskRead::PackageInfo => {
                let word = if read == DiskRead::Packages {
                    "problems"
                } else {
                    "info"
                };
                let path = script("lib/pkg_slots.py");
                match (self.python.as_ref(), text(&path)) {
                    (Some(python), Some(path))
                        if fs::metadata(&path).is_ok_and(|meta| meta.is_file()) =>
                    {
                        self.run(python, &[&path, word])
                    }
                    _ => String::new(),
                }
            }
            DiskRead::Monitor => self.script_output(Some(&script("monitor.sh")), &["--disks"]),
            DiskRead::Verdicts => self.script_output(self.verdicts.as_ref(), &["--list"]),
            DiskRead::StateProblems => self.script_output(Some(&script("state.sh")), &["problems"]),
            DiskRead::LiveState => self.script_output(Some(&script("live.sh")), &["check"]),
        })
    }

    fn is_root(&self) -> Result<bool, SystemError> {
        Ok(fs::metadata("/proc/self").is_ok_and(|meta| meta.uid() == 0))
    }

    fn is_capability_on(&self, name: &str) -> Result<bool, SystemError> {
        Ok(self.capabilities.is_on(name))
    }
}

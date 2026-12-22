//! The questions of the health check and the backup read about storage, asked of the tools that know (ADR 0036 SA9, SA1): `zpool`, `df`, `mountpoint`, `find`,
//! `systemctl list-unit-files` and `date`, and the files of the `SnapRAID` pool. Read only: no tool here changes anything, and which tools
//! may be asked is a list in this file, not an argument of the caller.

use super::config::Config;
use super::error::{SystemError, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

/// The tools that may be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tool {
    /// `zpool`.
    Zpool,
    /// `systemctl`.
    Systemctl,
    /// `df`.
    Df,
    /// `mountpoint`.
    Mountpoint,
    /// `find`.
    Find,
    /// `date`.
    Date,
}

impl Tool {
    const ALL: [Tool; 6] = [
        Tool::Zpool,
        Tool::Systemctl,
        Tool::Df,
        Tool::Mountpoint,
        Tool::Find,
        Tool::Date,
    ];

    fn name(self) -> &'static str {
        match self {
            Tool::Zpool => "zpool",
            Tool::Systemctl => "systemctl",
            Tool::Df => "df",
            Tool::Mountpoint => "mountpoint",
            Tool::Find => "find",
            Tool::Date => "date",
        }
    }
}

/// What a tool printed and whether it ended with exit code 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeAnswer {
    /// The standard output, whatever the exit code was.
    pub text: String,
    /// Whether the exit code was 0.
    pub is_good: bool,
}

/// The files of the `SnapRAID` pool that the health check looks at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapraidFiles {
    /// Whether `/var/lib/snapraid/members` is a file.
    pub has_members: bool,
    /// The text of the file of the last finished scrub, without trailing newlines; None when there is none.
    pub scrub_state: Option<String>,
    /// When `/var/lib/snapraid/snapraid.content` was last changed (`stat -c %Y`); None when there is no such file.
    pub content_changed: Option<i64>,
}

/// The storage as the health check and the backup read ask about it.
pub trait StorageProbe: fmt::Debug + Send + Sync {
    /// Read. Whether the tool is installed (`command -v`).
    ///
    /// # Errors
    /// None today.
    fn is_installed(&self, tool: Tool) -> Result<bool, SystemError>;

    /// Read. What the tool prints for these arguments; None when it is not installed or cannot run. The caller names only reads.
    ///
    /// # Errors
    /// None today.
    fn ask(&self, tool: Tool, args: &[&str]) -> Result<Option<ProbeAnswer>, SystemError>;

    /// Read. What `manage-pool.sh bulk --members` prints: name, size, state and role of each member of the bulk pool, tab separated; empty
    /// when it prints nothing or cannot run.
    ///
    /// # Errors
    /// None today.
    fn bulk_members(&self) -> Result<String, SystemError>;

    /// Read. The files of the `SnapRAID` pool.
    ///
    /// # Errors
    /// None today.
    fn snapraid_files(&self) -> Result<SnapraidFiles, SystemError>;
}

/// The [`StorageProbe`] of this machine.
#[derive(Debug)]
pub(crate) struct StorageTools {
    programs: BTreeMap<Tool, Program>,
    bash: Option<Program>,
    manage_pool: Option<PathBuf>,
    scrub_state: PathBuf,
    search_path: OsString,
    time_zone: Option<OsString>,
}

const TIME_LIMIT: Duration = Duration::from_secs(30);
const MEMBERS_TIME_LIMIT: Duration = Duration::from_mins(2);
const OUTPUT_LIMIT: usize = 1 << 20;
const SNAPRAID_MEMBERS: &str = "/var/lib/snapraid/members";
const SNAPRAID_CONTENT: &str = "/var/lib/snapraid/snapraid.content";

impl StorageTools {
    pub(crate) fn new(config: &Config) -> StorageTools {
        StorageTools {
            programs: Tool::ALL
                .iter()
                .filter_map(|tool| config.program(tool.name()).map(|program| (*tool, program)))
                .collect(),
            bash: config.program("bash"),
            manage_pool: config.script_path("manage-pool.sh"),
            scrub_state: PathBuf::from(
                config
                    .filled("HS_SCRUB_STATE")
                    .unwrap_or("/var/lib/hs/scrub.state"),
            ),
            search_path: config.search_path().to_os_string(),
            time_zone: config
                .named(["TZ"])
                .next()
                .map(|(_, value)| value.to_os_string()),
        }
    }

    fn run(
        &self,
        program: &Program,
        args: &[&str],
        limit: Duration,
        tool: Tool,
    ) -> Option<ProbeAnswer> {
        let env: Vec<(&str, &std::ffi::OsStr)> = if tool == Tool::Date {
            self.time_zone
                .iter()
                .map(|zone| ("TZ", zone.as_os_str()))
                .collect()
        } else {
            Vec::new()
        };
        let call = Call {
            program,
            args,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(limit),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Storage, "run", tool.name()).ok()?;
        Some(ProbeAnswer {
            text: String::from_utf8_lossy(&finished.stdout).into_owned(),
            is_good: finished.code == Some(0),
        })
    }
}

impl StorageProbe for StorageTools {
    fn is_installed(&self, tool: Tool) -> Result<bool, SystemError> {
        Ok(self.programs.contains_key(&tool))
    }

    fn ask(&self, tool: Tool, args: &[&str]) -> Result<Option<ProbeAnswer>, SystemError> {
        Ok(self
            .programs
            .get(&tool)
            .and_then(|program| self.run(program, args, TIME_LIMIT, tool)))
    }

    fn bulk_members(&self) -> Result<String, SystemError> {
        let (Some(bash), Some(script)) = (self.bash.as_ref(), self.manage_pool.as_ref()) else {
            return Ok(String::new());
        };
        let Some(script) = script.to_str() else {
            return Ok(String::new());
        };
        Ok(self
            .run(
                bash,
                &[script, "bulk", "--members"],
                MEMBERS_TIME_LIMIT,
                Tool::Zpool,
            )
            .map(|answer| answer.text)
            .unwrap_or_default())
    }

    fn snapraid_files(&self) -> Result<SnapraidFiles, SystemError> {
        let is_file = |path: &str| fs::metadata(path).is_ok_and(|meta| meta.is_file());
        Ok(SnapraidFiles {
            has_members: is_file(SNAPRAID_MEMBERS),
            scrub_state: fs::read(&self.scrub_state).ok().map(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .trim_end_matches('\n')
                    .to_string()
            }),
            content_changed: fs::metadata(SNAPRAID_CONTENT)
                .ok()
                .filter(fs::Metadata::is_file)
                .and_then(|meta| meta.modified().ok())
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok()),
        })
    }
}

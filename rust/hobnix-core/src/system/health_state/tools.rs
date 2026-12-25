//! The programs the health state asks: `systemctl` for the failed units and `mountpoint` for the temporary disks.

use super::HealthFiles;
use crate::system::error::SystemName;
use crate::system::process::{self, Call, Stderr, Stdin, Streams};
use std::path::Path;
use std::time::Duration;

impl HealthFiles {
    /// What `systemctl <args>` printed and whether it ended with exit code 0; None when it cannot run.
    pub(super) fn systemctl_output(&self, args: &[&str]) -> Option<(String, bool)> {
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
    pub(super) fn listed_units(&self, patterns: &[&str]) -> Vec<String> {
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
    pub(super) fn is_mountpoint(&self, folder: &Path) -> bool {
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

    /// `$(hostname)`: what it printed without trailing newlines; None when it cannot run.
    pub(super) fn hostname_output(&self) -> Option<String> {
        let call = Call {
            program: self.hostname.as_ref()?,
            args: &[],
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
        let finished = process::run(&call, SystemName::Health, "run", "hostname").ok()?;
        Some(
            String::from_utf8_lossy(&finished.stdout)
                .trim_end_matches('\n')
                .to_string(),
        )
    }
}

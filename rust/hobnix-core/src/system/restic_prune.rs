//! `restic`, the calls of `hs backup prune` (ADR 0036 SA2, SA6): clearing stale locks, and the retention with its prune, whose output is
//! passed on while it runs (a prune takes hours). The password is read by restic from a file; it never goes through the arguments or the
//! environment of a call.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::follow::{Followed, Follower, LineFollower, Watch};
use super::process::Stderr;
use super::program::Program;
use super::volumes::{RESTIC_ENVIRONMENT, Tool};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::Path;
use std::time::Duration;

/// Listing locks and unlocking are quick.
const LOCK_TIME_LIMIT: Duration = Duration::from_mins(10);
/// How long a wait for the next line of restic lasts before the loop asks again.
const LINE_WAIT: Duration = Duration::from_secs(1);

/// How many snapshots `restic forget` keeps per group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    /// `--keep-daily`.
    pub daily: u32,
    /// `--keep-weekly`.
    pub weekly: u32,
    /// `--keep-monthly`.
    pub monthly: u32,
}

/// The restic repository, as `hs backup prune` changes it.
pub trait ResticPrune: fmt::Debug + Send + Sync {
    /// Change. `restic unlock`, or `restic unlock --remove-all` when `remove_all` is set (it also removes the locks of live processes).
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails.
    fn unlock(
        &self,
        repository: &Path,
        password_file: &Path,
        remove_all: bool,
    ) -> Result<(), SystemError>;

    /// Read. The answer of `restic list locks`.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails.
    fn locks(&self, repository: &Path, password_file: &Path) -> Result<Vec<u8>, SystemError>;

    /// Change, long. `restic forget --group-by tags --keep-daily .. --keep-weekly .. --keep-monthly .. --prune`: deletes the
    /// snapshots beyond `keep` and the data no snapshot needs. Each line restic writes to its standard output is given to `on_line`
    /// when it is written; its error output goes to the error output of this process. There is no time limit.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails or is ended by a signal.
    fn forget_and_prune(
        &self,
        repository: &Path,
        password_file: &Path,
        keep: Retention,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError>;

    /// Read, long (`hs backup verify`). `restic check --read-data-subset=<percent>%`: checks the structure and reads a part of the
    /// stored data; restic takes a shared lock and changes nothing. Output as for [`ResticPrune::forget_and_prune`]; no time limit.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails or is ended by a signal.
    fn check_subset(
        &self,
        repository: &Path,
        password_file: &Path,
        percent: u32,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError>;
}

/// What restic reads: its cache, and how often it reports progress (`hs backup prune` sets it for a log that is not a terminal).
const PRUNE_ENVIRONMENT: [&str; 5] = [
    RESTIC_ENVIRONMENT[0],
    RESTIC_ENVIRONMENT[1],
    RESTIC_ENVIRONMENT[2],
    RESTIC_ENVIRONMENT[3],
    "RESTIC_PROGRESS_FPS",
];

/// The [`ResticPrune`] of this machine: the `restic` program.
#[derive(Debug)]
pub(crate) struct ResticPruneTool {
    restic: Tool,
    program: Option<Program>,
    environment: Vec<(&'static str, OsString)>,
    search_path: OsString,
}

impl ResticPruneTool {
    pub(crate) fn new(config: &Config) -> ResticPruneTool {
        ResticPruneTool {
            restic: Tool::new(config, "restic", &PRUNE_ENVIRONMENT),
            program: config.program("restic"),
            environment: config
                .named(PRUNE_ENVIRONMENT)
                .map(|(variable, value)| (variable, value.to_os_string()))
                .collect(),
            search_path: config.search_path().to_os_string(),
        }
    }
}

fn failure(action: &'static str, kind: SystemErrorKind) -> SystemError {
    SystemError::new(SystemName::Volumes, action, "restic", kind)
}

impl ResticPrune for ResticPruneTool {
    fn unlock(
        &self,
        repository: &Path,
        password_file: &Path,
        remove_all: bool,
    ) -> Result<(), SystemError> {
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let mut args = vec![
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "unlock",
        ];
        if remove_all {
            args.push("--remove-all");
        }
        self.restic
            .succeeded(&self.search_path, "unlock with", &args, LOCK_TIME_LIMIT)
            .map(drop)
    }

    fn locks(&self, repository: &Path, password_file: &Path) -> Result<Vec<u8>, SystemError> {
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let args = [
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "list",
            "locks",
        ];
        self.restic.succeeded(
            &self.search_path,
            "list the locks with",
            &args,
            LOCK_TIME_LIMIT,
        )
    }

    fn forget_and_prune(
        &self,
        repository: &Path,
        password_file: &Path,
        keep: Retention,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError> {
        const ACTION: &str = "forget and prune with";
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let (daily, weekly, monthly) = (
            keep.daily.to_string(),
            keep.weekly.to_string(),
            keep.monthly.to_string(),
        );
        let args = [
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "forget",
            "--group-by",
            "tags",
            "--keep-daily",
            daily.as_str(),
            "--keep-weekly",
            weekly.as_str(),
            "--keep-monthly",
            monthly.as_str(),
            "--prune",
        ];
        self.stream(ACTION, &args, on_line)
    }

    fn check_subset(
        &self,
        repository: &Path,
        password_file: &Path,
        percent: u32,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError> {
        const ACTION: &str = "check with";
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let subset = format!("--read-data-subset={percent}%");
        let args = [
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "check",
            subset.as_str(),
        ];
        self.stream(ACTION, &args, on_line)
    }
}

impl ResticPruneTool {
    /// Runs restic with `args` and gives each line of its standard output to `on_line` while it is written; no time limit.
    fn stream(
        &self,
        action: &'static str,
        args: &[&str],
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError> {
        let program = self
            .program
            .as_ref()
            .ok_or_else(|| failure(action, SystemErrorKind::NotFound))?;
        let environment: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(variable, value)| (*variable, value.as_os_str()))
            .collect();
        let mut follower = Follower::start(&Watch {
            program,
            args,
            search_path: &self.search_path,
            env: &environment,
            system: SystemName::Volumes,
            action,
            object: "restic",
            in_group: false,
            errors: Stderr::Terminal,
        })?;
        loop {
            match follower.next_line(LINE_WAIT) {
                Followed::Line(line) => on_line(&line),
                Followed::Nothing => {}
                Followed::Ended => break,
            }
        }
        match follower.finish() {
            Some(0) => Ok(()),
            code => Err(failure(action, SystemErrorKind::Exited(code))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    /// A `restic` that writes its arguments and one more line, and ends with `code`.
    fn tool(code: i32, name: &str) -> (ResticPruneTool, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("hobnix-rp-{}-{name}", std::process::id()));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("restic");
        fs::write(
            &script,
            format!("#!/bin/sh\necho \"$*\"\necho second\nexit {code}\n"),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let config = Config::from_variables([("PATH", dir.as_os_str())]);
        (ResticPruneTool::new(&config), dir)
    }

    #[test]
    fn the_lines_arrive_and_the_argv_is_the_retention_of_prune() {
        let (tool, dir) = tool(0, "ok");
        let mut lines = Vec::new();
        let keep = Retention {
            daily: 7,
            weekly: 4,
            monthly: 6,
        };
        tool.forget_and_prune(Path::new("/r"), Path::new("/p"), keep, &mut |line| {
            lines.push(line.to_string());
        })
        .unwrap();
        assert_eq!(
            lines,
            [
                "-r /r --password-file /p forget --group-by tags --keep-daily 7 --keep-weekly 4 --keep-monthly 6 --prune",
                "second"
            ]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_argv_of_check_is_the_subset_and_a_failure_is_passed_on() {
        let (good, dir) = tool(0, "check");
        let mut lines = Vec::new();
        good.check_subset(Path::new("/r"), Path::new("/p"), 10, &mut |line| {
            lines.push(line.to_string());
        })
        .unwrap();
        assert_eq!(
            lines,
            [
                "-r /r --password-file /p check --read-data-subset=10%",
                "second"
            ]
        );
        fs::remove_dir_all(dir).unwrap();
        let (failing, folder) = tool(1, "checkfail");
        let error = failing
            .check_subset(Path::new("/r"), Path::new("/p"), 10, &mut |_| {})
            .unwrap_err();
        assert!(matches!(error.kind(), SystemErrorKind::Exited(Some(1))));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_failing_restic_is_an_error_after_its_lines() {
        let (tool, dir) = tool(3, "fail");
        let mut count = 0;
        let keep = Retention {
            daily: 1,
            weekly: 1,
            monthly: 1,
        };
        let error = tool
            .forget_and_prune(Path::new("/r"), Path::new("/p"), keep, &mut |_| count += 1)
            .unwrap_err();
        assert_eq!(count, 2);
        assert!(matches!(error.kind(), SystemErrorKind::Exited(Some(3))));
        fs::remove_dir_all(dir).unwrap();
    }
}

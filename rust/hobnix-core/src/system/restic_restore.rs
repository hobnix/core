//! `restic restore`, the call of `hs backup restore` (ADR 0036 SA2, SA6): files of a snapshot are written below a target folder, and
//! restic's output is passed on while it runs. The password is read by restic from a file; it never goes through the arguments or the
//! environment of a call.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::follow::{Followed, Follower, LineFollower, Watch};
use super::process::Stderr;
use super::program::Program;
use super::volumes::RESTIC_ENVIRONMENT;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::Path;
use std::time::Duration;

/// How long a wait for the next line of restic lasts before the loop asks again.
const LINE_WAIT: Duration = Duration::from_secs(1);

/// What one `restic restore` is asked to do.
#[derive(Debug, Clone, Copy)]
pub struct RestoreCall<'a> {
    /// The restic repository directory.
    pub repository: &'a Path,
    /// The file that holds the repository password.
    pub password_file: &'a Path,
    /// `latest` or the id of a snapshot.
    pub snapshot: &'a str,
    /// The snapshot tag (`--tag`); none leaves the option out.
    pub tag: Option<&'a str>,
    /// The folder the files are written below (`--target`).
    pub target: &'a Path,
    /// The paths of the snapshot that are restored, one `--include` each (at least one).
    pub includes: &'a [&'a str],
}

/// The restic repository, as `hs backup restore` reads from it.
pub trait ResticRestorer: fmt::Debug + Send + Sync {
    /// Change, long. `restic restore <snapshot> [--tag <tag>] --target <target> --include <path> ...`: overwrites the files below
    /// `target` with those of the snapshot (it deletes nothing). Each line restic writes to its standard output is given to
    /// `on_line` when it is written; its error output goes to the error output of this process. There is no time limit.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails or is ended by a signal.
    fn restore(
        &self,
        call: &RestoreCall<'_>,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError>;
}

/// The [`ResticRestorer`] of this machine: the `restic` program.
#[derive(Debug)]
pub(crate) struct ResticRestorerTool {
    program: Option<Program>,
    environment: Vec<(&'static str, OsString)>,
    search_path: OsString,
}

impl ResticRestorerTool {
    pub(crate) fn new(config: &Config) -> ResticRestorerTool {
        ResticRestorerTool {
            program: config.program("restic"),
            environment: config
                .named(RESTIC_ENVIRONMENT)
                .map(|(variable, value)| (variable, value.to_os_string()))
                .collect(),
            search_path: config.search_path().to_os_string(),
        }
    }
}

fn failure(action: &'static str, kind: SystemErrorKind) -> SystemError {
    SystemError::new(SystemName::Volumes, action, "restic", kind)
}

impl ResticRestorer for ResticRestorerTool {
    fn restore(
        &self,
        call: &RestoreCall<'_>,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<(), SystemError> {
        const ACTION: &str = "restore with";
        let program = self
            .program
            .as_ref()
            .ok_or_else(|| failure(ACTION, SystemErrorKind::NotFound))?;
        let (repository, password_file, target) = (
            call.repository.to_string_lossy(),
            call.password_file.to_string_lossy(),
            call.target.to_string_lossy(),
        );
        let mut args = vec![
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "restore",
            call.snapshot,
        ];
        if let Some(tag) = call.tag {
            args.extend(["--tag", tag]);
        }
        args.extend(["--target", target.as_ref()]);
        for include in call.includes {
            args.extend(["--include", include]);
        }
        let environment: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(variable, value)| (*variable, value.as_os_str()))
            .collect();
        let mut follower = Follower::start(&Watch {
            program,
            args: &args,
            search_path: &self.search_path,
            env: &environment,
            system: SystemName::Volumes,
            action: ACTION,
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
            code => Err(failure(ACTION, SystemErrorKind::Exited(code))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    /// A `restic` that writes its arguments and one more line, and ends with `code`.
    fn tool(code: i32, name: &str) -> (ResticRestorerTool, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("hobnix-rr-{}-{name}", std::process::id()));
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
        (ResticRestorerTool::new(&config), dir)
    }

    fn call() -> RestoreCall<'static> {
        RestoreCall {
            repository: Path::new("/r"),
            password_file: Path::new("/p"),
            snapshot: "latest",
            tag: Some("shares"),
            target: Path::new("/t"),
            includes: &["/bulk/shares/a"],
        }
    }

    #[test]
    fn the_argv_is_exactly_restore_tag_target_include() {
        let (tool, dir) = tool(0, "ok");
        let mut lines = Vec::new();
        tool.restore(&call(), &mut |line| lines.push(line.to_string()))
            .unwrap();
        assert_eq!(
            lines,
            [
                "-r /r --password-file /p restore latest --tag shares --target /t --include /bulk/shares/a",
                "second"
            ]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_include_is_its_own_option_in_the_order_given() {
        let (tool, dir) = tool(0, "many");
        let mut lines = Vec::new();
        let many = RestoreCall {
            includes: &["/a", "/b c", "/d"],
            ..call()
        };
        tool.restore(&many, &mut |line| lines.push(line.to_string()))
            .unwrap();
        assert_eq!(
            lines.first().map(String::as_str),
            Some(
                "-r /r --password-file /p restore latest --tag shares --target /t --include /a --include /b c --include /d"
            )
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failing_restic_is_an_error_after_its_lines() {
        let (tool, dir) = tool(3, "fail");
        let mut count = 0;
        let error = tool.restore(&call(), &mut |_| count += 1).unwrap_err();
        assert_eq!(count, 2);
        assert!(matches!(error.kind(), SystemErrorKind::Exited(Some(3))));
        fs::remove_dir_all(dir).unwrap();
    }
}

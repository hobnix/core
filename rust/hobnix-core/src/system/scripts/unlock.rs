//! The unlock of the storage for the web interface (#1433): `hs sys unlock stdin` with the passphrase on its input. Like `_unlock` of
//! scripts/web-serve.py it runs in a transient unit of its own (`systemd-run --pipe --wait`), because the vault it mounts must be
//! seen by the host: a service with `PrivateTmp` has a mount namespace that the host does not share. 180 s at most.

use super::super::process::{self, Call, Stderr, Stdin, Streams};
use super::super::program::Program;
use super::sys_read::{NO_TIME, NOT_RUN};
use super::{BashScripts, OUTPUT_LIMIT, SystemName, whole_text};
use crate::Secret;
use std::ffi::OsStr;
use std::time::Duration;

/// web-serve.py: the unlock gets three minutes.
const UNLOCK_TIME_LIMIT: Duration = Duration::from_mins(3);

impl BashScripts {
    /// The exit code and output of the unlock with `line` on its input; 124 and no output when it did not end in time, 127 when it could
    /// not run or answered more than can be kept.
    pub(super) fn run_unlock(&self, line: &Secret) -> (i32, String) {
        let Some((program, args)) = self.unlock_command() else {
            return (NOT_RUN, String::new());
        };
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let env: Vec<(&str, &OsStr)> = self
            .sys
            .variables
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_os_str()))
            .collect();
        let call = Call {
            program,
            args: &args,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::Unkept {
                stdin: Stdin::Secret(line),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(UNLOCK_TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        match process::run(&call, SystemName::Scripts, "unlock", "hs sys unlock") {
            Ok(finished) => match whole_text(&finished) {
                Some(text) => (finished.code.unwrap_or(-1), text),
                None => (NOT_RUN, String::new()),
            },
            Err(error) if *error.kind() == super::SystemErrorKind::TimedOut => {
                (NO_TIME, String::new())
            }
            Err(_) => (NOT_RUN, String::new()),
        }
    }

    /// The program and its arguments: `hs sys unlock stdin`, or `systemd-run` with the same after its own options; None when one is missing.
    fn unlock_command(&self) -> Option<(&Program, Vec<String>)> {
        let hs = self.sys.program.as_ref()?;
        let tail = ["sys", "unlock", "stdin"].map(str::to_owned);
        if !self.sys.unlock_in_unit {
            return Some((hs, tail.to_vec()));
        }
        let runner = self.sys.systemd_run.as_ref()?;
        let mut args = runner.arguments.clone();
        args.extend(
            [
                "--quiet",
                "--pipe",
                "--collect",
                "--wait",
                "--setenv=HS_CALLER=web",
            ]
            .map(str::to_owned),
        );
        args.push(format!(
            "--setenv=PATH={}",
            self.search_path.to_string_lossy()
        ));
        args.push("--".to_owned());
        args.push(hs.path().to_string_lossy().into_owned());
        args.extend(tail);
        Some((&runner.program, args))
    }
}

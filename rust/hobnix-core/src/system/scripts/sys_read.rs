//! `hs sys <words>` for the web interface (#1431 step 3a): the one program of the web socket that is not a script of its own. Like
//! scripts/web-serve.py `_run` it gets the environment of this program, so that every `sys` row finds what it reads; `HS_ACTOR` names
//! the person or token the request runs for. The words are an argument list, never a command line.

use super::super::config::{CommandLine, Config};
use super::super::error::SystemErrorKind;
use super::super::process::{self, Call, Stderr, Stdin, Streams};
use super::super::program::Program;
use super::{BashScripts, OUTPUT_LIMIT};
use super::{SystemName, whole_text};
use std::ffi::{OsStr, OsString};
use std::time::Duration;

/// web-serve.py `Reads.fetch`: a read gets 30 s.
const SYS_READ_TIME_LIMIT: Duration = Duration::from_secs(30);
/// What `hs config migrate-settings` may take before `hs sync` goes on.
const QUIET_TIME_LIMIT: Duration = Duration::from_mins(1);
/// web-serve.py `RC_TIMEOUT`: the exit code of a run that did not end in time.
pub(super) const NO_TIME: i32 = 124;
/// web-serve.py `RC_NOT_RUN`: the exit code of a run that could not start.
pub(super) const NOT_RUN: i32 = 127;

/// What a request must not hand on: a name that holds a secret (a `*_FILE`, `*_DIR` or `*_PATH` only names where one is).
fn holds_secret(name: &str) -> bool {
    let secret = ["PASSPHRASE", "PASSWORD", "SECRET"]
        .iter()
        .any(|word| name.contains(word));
    secret
        && !["_FILE", "_DIR", "_PATH"]
            .iter()
            .any(|end| name.ends_with(end))
}

/// The program `hs` (`HS_WEB_HS` names another) and the environment a `sys` read or change runs in. `HS_CALLER` is `web` here, as in the
/// unit hs-web, and not in the unit of hobnixd: the daemon's other scripts are not asked for by the web interface.
#[derive(Debug)]
pub(super) struct SysRead {
    pub(super) program: Option<Program>,
    /// `systemd-run`, for the unlock; None when there is none.
    pub(super) systemd_run: Option<CommandLine>,
    /// Whether the unlock runs in a unit of its own (`HS_WEB_UNLOCK_IN_UNIT` is not `0`).
    pub(super) unlock_in_unit: bool,
    pub(super) variables: Vec<(String, OsString)>,
}

impl SysRead {
    pub(super) fn of(config: &Config) -> SysRead {
        SysRead {
            program: config.program(config.filled("HS_WEB_HS").unwrap_or("hs")),
            systemd_run: config.systemd_run(),
            unlock_in_unit: config.filled("HS_WEB_UNLOCK_IN_UNIT") != Some("0"),
            variables: config
                .all_text_names()
                .filter(|(name, _)| {
                    !holds_secret(name)
                        && !matches!(*name, "HS_ACTOR" | "HS_CALLER" | "HS_REQUEST_ID")
                })
                .map(|(name, value)| (name.to_string(), value.to_os_string()))
                .chain([("HS_CALLER".to_string(), OsString::from("web"))])
                .collect(),
        }
    }
}

impl BashScripts {
    /// The environment of a `sys` run for `actor`: that of this program, without secrets, and `HS_CALLER=web`.
    pub(super) fn sys_environment<'a>(&'a self, actor: &'a str) -> Vec<(&'a str, &'a OsStr)> {
        let mut env: Vec<(&str, &OsStr)> = self
            .sys
            .variables
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_os_str()))
            .collect();
        if !actor.is_empty() {
            env.push(("HS_ACTOR", OsStr::new(actor)));
        }
        env
    }

    /// The exit code and output of `hs sys <argv>` for `actor`; 124 and no output when it did not end in time, 127 when it could not
    /// run or answered more than can be kept.
    pub(super) fn run_sys_read(&self, argv: &[String], actor: &str) -> (i32, String) {
        let Some(program) = self.sys.program.as_ref() else {
            return (NOT_RUN, String::new());
        };
        let mut words: Vec<&str> = vec!["sys"];
        words.extend(argv.iter().map(String::as_str));
        let env = self.sys_environment(actor);
        let call = Call {
            program,
            args: &words,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(SYS_READ_TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        match process::run(&call, SystemName::Scripts, "read", "hs sys") {
            Ok(finished) => match whole_text(&finished) {
                Some(text) => (finished.code.unwrap_or(-1), text),
                None => (NOT_RUN, String::new()),
            },
            Err(error) if *error.kind() == SystemErrorKind::TimedOut => (NO_TIME, String::new()),
            Err(_) => (NOT_RUN, String::new()),
        }
    }

    /// The exit code of `hs <words>` (a command of a person, not a row of `sys`) with the environment of this program and `HS_QUIET_OK=1`, its
    /// output dropped; 124 when it did not end in time, 127 when it could not run.
    pub(super) fn run_hs_quiet(&self, words: &[&str]) -> i32 {
        let Some(program) = self.sys.program.as_ref() else {
            return NOT_RUN;
        };
        let mut env = self.sys_environment("");
        env.push(("HS_QUIET_OK", OsStr::new("1")));
        let call = Call {
            program,
            args: words,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(QUIET_TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        match process::run(&call, SystemName::Scripts, "run", "hs") {
            Ok(finished) => finished.code.unwrap_or(-1),
            Err(error) if *error.kind() == SystemErrorKind::TimedOut => NO_TIME,
            Err(_) => NOT_RUN,
        }
    }

    /// The bytes of `hs sys <argv>` for `actor`: at most `limit`, from a run that ended in time with 0 (`Scripts::sys_bytes`).
    pub(super) fn run_sys_bytes(
        &self,
        argv: &[String],
        actor: &str,
        limit: usize,
    ) -> Option<Vec<u8>> {
        let program = self.sys.program.as_ref()?;
        let mut words: Vec<&str> = vec!["sys"];
        words.extend(argv.iter().map(String::as_str));
        let env = self.sys_environment(actor);
        let call = Call {
            program,
            args: &words,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(SYS_READ_TIME_LIMIT),
            output_limit: limit.saturating_add(1),
            run_as: None,
        };
        let finished = process::run(&call, SystemName::Scripts, "read", "hs sys").ok()?;
        (finished.code == Some(0) && !finished.stdout.is_empty() && finished.stdout.len() <= limit)
            .then_some(finished.stdout)
    }
}

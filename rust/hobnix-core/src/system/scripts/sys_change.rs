//! `hs sys <area> plan|start ...` for the web interface (#1431 step 3b): as `sys_read`, with the input of the change, the request id of
//! a start (`HS_REQUEST_ID`) and 60 s. The words are an argument list, never a command line; the input is never in them.

use super::super::error::SystemErrorKind;
use super::super::process::{self, Call, Stderr, Stdin, Streams};
use super::sys_read::{NO_TIME, NOT_RUN};
use super::{BashScripts, OUTPUT_LIMIT, SysChange, SystemName, whole_text};
use std::ffi::OsStr;
use std::time::Duration;

/// web-serve.py `CHANGE_LIMIT`: a plan or start gets 60 s.
const SYS_CHANGE_TIME_LIMIT: Duration = Duration::from_mins(1);

impl BashScripts {
    /// The exit code and output of `hs sys <argv>` for `change`; 124 and no output when it did not end in time, 127 when it could not
    /// run or answered more than can be kept.
    pub(super) fn run_sys_change(&self, change: &SysChange<'_>) -> (i32, String) {
        let Some(program) = self.sys.program.as_ref() else {
            return (NOT_RUN, String::new());
        };
        let mut words: Vec<&str> = vec!["sys"];
        words.extend(change.argv.iter().map(String::as_str));
        let mut env: Vec<(&str, &OsStr)> = self
            .sys
            .variables
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_os_str()))
            .collect();
        env.push(("HS_ACTOR", OsStr::new(change.actor)));
        if let Some(request) = change.request {
            env.push(("HS_REQUEST_ID", OsStr::new(request.as_str())));
        }
        let call = Call {
            program,
            args: &words,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::Unkept {
                stdin: change.stdin.map_or(Stdin::Closed, Stdin::Secret),
                stderr: Stderr::Dropped,
            },
            time_limit: Some(SYS_CHANGE_TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        match process::run(&call, SystemName::Scripts, "change", "hs sys") {
            Ok(finished) => match whole_text(&finished) {
                Some(text) => (finished.code.unwrap_or(-1), text),
                None => (NOT_RUN, String::new()),
            },
            Err(error) if *error.kind() == SystemErrorKind::TimedOut => (NO_TIME, String::new()),
            Err(_) => (NOT_RUN, String::new()),
        }
    }
}

//! One read of the live collector (hobnix/core#1341 step 5c): `hs sys <words>` as `scripts/live-collect.py` `hs_run` runs it, but with the
//! environment `SysRead` keeps (no secret names) and `HS_CALLER=ui`. The error output is kept: it is the text of a failure.

use super::super::error::SystemErrorKind;
use super::super::process::{self, Call, Streams};
use super::sys_read::{NO_TIME, NOT_RUN};
use super::{BashScripts, LiveRead, OUTPUT_LIMIT, SystemName, whole_text};
use std::ffi::{OsStr, OsString};
use std::time::Duration;

/// `hs_run` of the collector: a read gets 90 s.
const LIVE_READ_TIME_LIMIT: Duration = Duration::from_secs(90);

impl BashScripts {
    /// See [`super::Scripts::live_read`].
    pub(super) fn run_live_read(&self, words: &[String]) -> LiveRead {
        let Some(program) = self.sys.program.as_ref() else {
            return not_run("no program hs");
        };
        let mut args: Vec<&str> = vec!["sys"];
        args.extend(words.iter().map(String::as_str));
        let ui = OsString::from("ui");
        let env: Vec<(&str, &OsStr)> = self
            .sys
            .variables
            .iter()
            .filter(|(name, _)| name != "HS_CALLER")
            .map(|(name, value)| (name.as_str(), value.as_os_str()))
            .chain([("HS_CALLER", ui.as_os_str())])
            .collect();
        let call = Call {
            program,
            args: &args,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::KeptErrors,
            time_limit: Some(LIVE_READ_TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        match process::run(&call, SystemName::Scripts, "read", "hs sys") {
            Ok(finished) => match whole_text(&finished) {
                Some(out) => LiveRead {
                    code: finished.code.unwrap_or(-1),
                    out,
                    err: String::from_utf8_lossy(&finished.stderr).into_owned(),
                },
                None => not_run("the answer is more than can be kept"),
            },
            Err(error) if *error.kind() == SystemErrorKind::TimedOut => LiveRead {
                code: NO_TIME,
                out: String::new(),
                err: "timeout after 90 s".to_string(),
            },
            Err(error) => not_run(&error.to_string()),
        }
    }
}

/// `capability_on` asks the shell function of lib/capability.sh: a question gets 10 s.
const CAPABILITY_TIME_LIMIT: Duration = Duration::from_secs(10);

impl BashScripts {
    /// See [`super::Scripts::capability_on`].
    pub(super) fn run_capability_on(&self, name: &str) -> bool {
        let (Some(bash), Some(library)) = (self.bash.as_ref(), self.in_folder("lib/capability.sh"))
        else {
            return false;
        };
        let args = [
            "-c",
            ". \"$1\"; capability_on \"$2\"",
            "_",
            library.as_str(),
            name,
        ];
        let env: Vec<(&str, &OsStr)> = self
            .sys
            .variables
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_os_str()))
            .collect();
        let call = Call {
            program: bash,
            args: &args,
            search_path: &self.search_path,
            env: &env,
            streams: Streams::KeptErrors,
            time_limit: Some(CAPABILITY_TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        process::run(&call, SystemName::Scripts, "ask", "capability_on")
            .is_ok_and(|finished| finished.code == Some(0))
    }
}

fn not_run(reason: &str) -> LiveRead {
    LiveRead {
        code: NOT_RUN,
        out: String::new(),
        err: reason.to_string(),
    }
}

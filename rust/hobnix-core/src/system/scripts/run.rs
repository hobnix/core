//! One run of one script with bash, or of another program in its place.

use super::super::error::{SystemError, SystemErrorKind, SystemName};
use super::super::process::{self, Call, Finished, Streams};
use super::super::program::Program;
use super::environment::Environment;
use super::{BashScripts, OUTPUT_LIMIT};
use std::ffi::OsStr;
use std::time::Duration;

/// One run of one script.
#[derive(Debug)]
pub(super) struct Run<'a> {
    pub(super) action: &'static str,
    /// None when the folder of the scripts is not known.
    pub(super) script: Option<&'a str>,
    pub(super) args: &'a [&'a str],
    pub(super) environment: &'a Environment,
    pub(super) streams: Streams<'a>,
    pub(super) time_limit: Option<Duration>,
}

impl BashScripts {
    /// A file under the folder of the scripts.
    pub(super) fn in_folder(&self, file: &str) -> Option<String> {
        self.folder
            .as_ref()
            .map(|folder| format!("{folder}/{file}"))
    }

    pub(super) fn run(&self, run: Run<'_>) -> Result<Finished, SystemError> {
        self.run_with(self.bash.as_ref(), "bash", run)
    }

    /// `run` with `program` (called `called`) in place of bash.
    pub(super) fn run_with(
        &self,
        program: Option<&Program>,
        called: &'static str,
        run: Run<'_>,
    ) -> Result<Finished, SystemError> {
        let missing = |object| {
            SystemError::new(
                SystemName::Scripts,
                run.action,
                object,
                SystemErrorKind::NotFound,
            )
        };
        let script = run.script.ok_or_else(|| missing("HS_SCRIPTS"))?;
        let program = program.ok_or_else(|| missing(called))?;
        let mut args = vec![script];
        args.extend_from_slice(run.args);
        let environment: Vec<(&str, &OsStr)> = run
            .environment
            .variables
            .iter()
            .map(|(name, value)| (*name, value.as_os_str()))
            .collect();
        let call = Call {
            program,
            args: &args,
            search_path: &self.search_path,
            env: &environment,
            streams: run.streams,
            time_limit: run.time_limit,
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        process::run(&call, SystemName::Scripts, run.action, script)
    }
}

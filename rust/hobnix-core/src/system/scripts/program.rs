//! The programs of package operations (ADR 0045 O5, A4): started by `lib/ext_proto.py` as a command of a package is (ADR 0010).

use super::super::error::{SystemError, SystemErrorKind, SystemName};
use super::super::process::{Stderr, Stdin, Streams};
use super::run::Run;
use super::{BashScripts, ProgramAnswer, ProgramCall};
use crate::{Error, Result, Secret};
use serde_json::Value;
use std::time::Duration;

/// The time the runner gets past the program's limit to stop it and answer.
const RUNNER_MARGIN: Duration = Duration::from_mins(1);
/// The longest a job of a package may run (`MAX_JOB_TIMEOUT` of `ext_proto.py`).
const LONGEST: Duration = Duration::from_hours(7 * 24);
const ACTION: &str = "run the operation of the package";

impl BashScripts {
    pub(super) fn run_package_program(&self, call: &ProgramCall<'_>) -> Result<ProgramAnswer> {
        let script = self.in_folder("lib/ext_proto.py");
        let limit = call.limit_s.to_string();
        let mut args = vec!["call", "--job", "--input-stdin", "--caller", call.caller];
        args.push(if call.is_quiet_limit {
            "--quiet"
        } else {
            "--timeout"
        });
        args.push(&limit);
        if let Some(package) = call.confine {
            args.extend(["--confine", package]);
        }
        for word in call.words {
            args.extend(["--command", word]);
        }
        args.extend(["--", call.program]);
        let time_limit = if call.is_quiet_limit {
            LONGEST
        } else {
            Duration::from_secs(call.limit_s)
        };
        // not a secret: this is how text reaches the standard input of a program
        let input = Secret::new(call.input);
        let failure = |kind| SystemError::new(SystemName::Scripts, ACTION, call.program, kind);
        let finished = self
            .run_with(
                self.python.as_ref(),
                "python3",
                Run {
                    action: ACTION,
                    script: script.as_deref(),
                    args: &args,
                    environment: &self.program_environment,
                    streams: Streams::Unkept {
                        stdin: Stdin::Secret(&input),
                        stderr: Stderr::Terminal,
                    },
                    time_limit: Some(time_limit.saturating_add(RUNNER_MARGIN)),
                },
            )
            .map_err(|error| Error::failed("the operation could not be run").because(error))?;
        answer_of(&finished.stdout).ok_or_else(|| {
            Error::failed("the operation gave no answer")
                .because(failure(SystemErrorKind::Exited(finished.code)))
        })
    }
}

/// The `outcome` line of `ext_proto.py`.
fn answer_of(stdout: &[u8]) -> Option<ProgramAnswer> {
    let text = std::str::from_utf8(stdout).ok()?;
    let outcome: Value = serde_json::from_str(text.lines().last()?).ok()?;
    let code = outcome.get("code")?.as_str()?.to_string();
    let result = outcome.get("result");
    let said = result
        .and_then(|result| result.pointer("/error/message"))
        .and_then(Value::as_str)
        .or_else(|| outcome.get("reason").and_then(Value::as_str))
        .unwrap_or_default();
    Some(ProgramAnswer {
        message: said.lines().next().unwrap_or_default().to_string(),
        data: result
            .and_then(|result| result.get("data"))
            .cloned()
            .unwrap_or(Value::Null),
        code,
    })
}

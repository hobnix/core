//! `hobnix ct plan|start <ct> start|stop [--autostart off|no]`: the operations `instance start` and `instance stop`, planned or
//! started as a core job, answered with the lines of `hs sys ct plan|start` (scripts/ct-change.sh, which hands these two actions
//! here). The lines, their order and the exit codes are those of the script (tests/ct-change.sh runs both).

use crate::{jobs, output};
use hobnix_core::jobs::RequestId;
use hobnix_core::locks::Busy;
use hobnix_core::ops::{self, Plan, Requester};
use hobnix_core::runner::{KernelLocker, Origin, Started, StoreBook};
use hobnix_core::system::{Config, Host, SystemError, UnitName};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Value, json};
use std::error::Error as _;

/// What the words ask for.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Request<'a> {
    /// `start` (a job) or `plan` (only the lines).
    pub(super) is_start: bool,
    pub(super) instance: &'a str,
    /// `stop` or `start`.
    pub(super) is_stop: bool,
    /// `--autostart off|no` with a stop: also keep it off at boot.
    pub(super) keep_off: bool,
}

/// A refusal of the words, as `refuse_code` in ct-change.sh writes it: the code of scripts/lib/error-codes.tsv and the reason.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refusal {
    code: &'static str,
    reason: String,
}

fn refusal(code: &'static str, reason: impl Into<String>) -> Refusal {
    Refusal {
        code,
        reason: reason.into(),
    }
}

/// The checks of ct-change.sh, in its order, for the two actions it hands here. `args` = everything after `ct`.
pub(super) fn parse(args: &[String]) -> std::result::Result<Request<'_>, Refusal> {
    let word = |index: usize| args.get(index).map_or("", String::as_str);
    let instance = word(1);
    let valid_name = instance.starts_with(|first: char| first.is_ascii_lowercase())
        && instance.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        });
    if !valid_name {
        return Err(refusal("name.invalid", "invalid instance name"));
    }
    let is_stop = match word(2) {
        "start" => false,
        "stop" => true,
        _ => return Err(refusal("action.unknown", "unknown action")),
    };
    if instance == "all" {
        return Err(refusal("ct.all-misuse", "'all' is only for update-all"));
    }
    let autostart = match args.get(3..).unwrap_or_default() {
        [] => None,
        [option, value] if option == "--autostart" => Some(value.as_str()),
        [option, ..] if option == "--autostart" => {
            return Err(refusal("ct.value-invalid", "autostart is on or off"));
        }
        [option, ..] => {
            return Err(refusal(
                "option.unknown",
                format!("unknown option {option}"),
            ));
        }
    };
    let keep_off = match autostart {
        None => false,
        Some(value) if !matches!(value, "on" | "off" | "yes" | "no") => {
            return Err(refusal("ct.value-invalid", "autostart is on or off"));
        }
        Some(_) if !is_stop => {
            return Err(refusal(
                "ct.option-misplaced",
                "--autostart belongs to set and stop",
            ));
        }
        Some("off" | "no") => true,
        Some(_) => {
            return Err(refusal(
                "ct.value-invalid",
                "a stop can only keep the instance off at boot: --autostart off",
            ));
        }
    };
    Ok(Request {
        is_start: word(0) == "start",
        instance,
        is_stop,
        keep_off,
    })
}

/// Who asked, as the record of a job names it: `HS_CALLER` read as scripts/lib/job.sh reads it, and the login.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Asker {
    pub(crate) source: &'static str,
    pub(crate) initiator: String,
}

pub(crate) fn asker(variable: impl Fn(&str) -> Option<String>) -> Asker {
    let filled = |name: &str| variable(name).filter(|value| !value.is_empty());
    let source = match filled("HS_CALLER").as_deref() {
        Some("web" | "ui") => "web",
        Some("ext") => "extension",
        Some("timer") => "timer",
        _ => "cli",
    };
    let initiator = filled("HS_JOB_INITIATOR")
        .or_else(|| filled("SUDO_USER"))
        .or_else(|| filled("USER"))
        .unwrap_or_default();
    Asker { source, initiator }
}

/// Writes the answer of `request` and returns the exit code.
pub(super) fn run(request: &Request<'_>, requester: &Requester, config: &Config) -> Result<u8> {
    let name = if request.is_stop {
        "instance stop"
    } else {
        "instance start"
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let input = if request.is_stop {
        json!({"instance": request.instance, "keep_off": request.keep_off})
    } else {
        json!({"instance": request.instance})
    };
    let host = Host::from_config(config);
    let answer = if request.is_start {
        start(&operation, requester, &input, &host, config)
    } else {
        operation
            .plan(requester, &input, &host)
            .map(|plan| (plan_lines(request, &plan), Vec::new()))
    };
    match answer {
        Ok((lines, problems)) => {
            output::answer(&lines)?;
            let mut written = Ok(());
            for problem in &problems {
                // the job runs all the same; the first line that could not be written decides the exit code
                written = written.and(output::error_line(format_args!("hobnix: {problem}")));
            }
            Ok(output::exit_with(written, EXIT_OK))
        }
        Err(error) => {
            output::answer(&refused_lines(&error, request.is_start))?;
            let written = cause_line(&error, request.is_start).map_or(Ok(()), output::error_line);
            Ok(output::exit_with(written, EXIT_REFUSED))
        }
    }
}

/// Starts the job and gives `status started` and the unit of the job: of a new one, or of the one this request id started already;
/// with the problems of the start that did not stop the job.
fn start(
    operation: &ops::Operation,
    requester: &Requester,
    input: &Value,
    host: &Host,
    config: &Config,
) -> Result<(String, Vec<String>)> {
    let asker = asker(|name| std::env::var(name).ok());
    let origin = Origin {
        request: RequestId::from_env()?,
        source: asker.source,
        initiator: &asker.initiator,
    };
    let store = jobs::open_store()?;
    // the same kernel locks as the shell commands (ADR 0038 JR6), so a bash restart and a core stop exclude each other
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host,
    };
    let desk = StoreBook {
        store: &store,
        host,
    };
    let (job, problems) = match operation.start(requester, input, origin, host, &desk, &locker)? {
        Started::New { job, problems } => (job, problems),
        Started::Existing { job } => (job, Vec::new()),
    };
    let unit = UnitName::for_job(&job)?;
    let lines = format!("status\tstarted\nunit\t{}\n", unit.as_str());
    Ok((lines, problems))
}

/// The lines of the plan: heading, steps, notes, then the Incus commands the job runs.
fn plan_lines(request: &Request<'_>, plan: &Plan<Value>) -> String {
    let ct = request.instance;
    let action = if request.is_stop { "stop" } else { "start" };
    let mut lines = vec!["status\tok".to_string(), format!("heading\t{action} {ct}")];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    lines.push(format!("command\tincus {action} {ct}"));
    if request.keep_off {
        lines.push(format!("command\tincus config unset {ct} boot.autostart"));
    }
    lines.push("long\tno".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

/// The lines of a refusal. A held lock is `instance.busy` and a job that could not be started `job.start-failed`, as in
/// ct-change.sh; anything else is one `reason` line per line of its text, as the script shows a refused dry run.
fn refused_lines(error: &Error, is_start: bool) -> String {
    let busy = error
        .source()
        .is_some_and(|cause| cause.downcast_ref::<Busy>().is_some());
    let code = if busy {
        Some("instance.busy")
    } else if is_start && matches!(error, Error::Failed(_)) {
        Some("job.start-failed")
    } else {
        None
    };
    let mut lines = vec!["status\trefused".to_string()];
    lines.extend(
        error
            .message()
            .lines()
            .map(|line| format!("reason\t{line}")),
    );
    lines.extend(code.map(|code| format!("code\t{code}")));
    lines.into_iter().map(|line| line + "\n").collect()
}

/// What caused a refusal that is not a held lock, for standard error. A job that could not be started gives what systemd-run said,
/// as the script passes it on; any other cause is `hobnix: <cause>`.
fn cause_line(error: &Error, is_start: bool) -> Option<String> {
    let cause = error.source()?;
    if cause.downcast_ref::<Busy>().is_some() {
        return None;
    }
    let said = cause
        .downcast_ref::<SystemError>()
        .and_then(SystemError::detail)
        .filter(|_| is_start && matches!(error, Error::Failed(_)));
    Some(said.map_or_else(|| format!("hobnix: {cause}"), str::to_string))
}

/// The lines of a refusal of the words.
pub(super) fn refused_words(refusal: &Refusal) -> String {
    format!(
        "status\trefused\nreason\t{}\ncode\t{}\n",
        refusal.reason, refusal.code
    )
}

#[cfg(test)]
mod tests;

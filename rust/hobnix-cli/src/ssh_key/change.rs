//! `hobnix ssh-key plan|start add <public key line>|remove <id> [--confirm remove]`: the operations `ssh-key add` and `ssh-key remove`,
//! answered with the lines of `hs sys ssh-key plan|start` (scripts/ssh-key-change.sh, which hands both verbs here). The checks come in
//! the order of the script, and so do the lines and the exit codes. `start` does the change in this process (it is a quick change of
//! machine.toml, ADR 0046 C5), so the answer is `status done` as the script gave it.

use crate::output;
use hobnix_core::locks::Busy;
use hobnix_core::ops::{self, KeyRefusal, Plan, Requester};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Value, json};
use std::error::Error as _;

/// The word that confirms a removal.
const CONFIRM_WORD: &str = "remove";
/// What the words ask for.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Request<'a> {
    is_start: bool,
    is_remove: bool,
    /// The key line (add) or the id (remove).
    argument: &'a str,
    /// What `--confirm` said; empty when it was not given.
    confirm: &'a str,
}

/// A refusal of the words, as `refuse_code` in ssh-key-change.sh writes it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refusal {
    code: &'static str,
    reason: &'static str,
}

/// The checks of ssh-key-change.sh before it reads the keys, in its order. `args` = everything after `ssh-key`.
pub(super) fn parse(args: &[String]) -> std::result::Result<Request<'_>, Refusal> {
    let word = |index: usize| args.get(index).map_or("", String::as_str);
    let is_remove = match word(1) {
        "add" => false,
        "remove" => true,
        _ => {
            return Err(Refusal {
                code: "action.unknown",
                reason: "unknown action (add or remove)",
            });
        }
    };
    if args.len() < 3 {
        return Err(Refusal {
            code: "ssh.key-missing",
            reason: "give the public key or the id of the key as one argument",
        });
    }
    let mut confirm = "";
    let mut options = args.get(3..).unwrap_or_default().iter();
    while let Some(option) = options.next() {
        if option != "--confirm" {
            return Err(Refusal {
                code: "option.unknown",
                reason: "unknown option",
            });
        }
        confirm = options.next().map_or("", String::as_str);
    }
    Ok(Request {
        is_start: word(0) == "start",
        is_remove,
        argument: word(2),
        confirm,
    })
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let requester = crate::ct::requester(|name| std::env::var(name).ok());
    let answer = match parse(args) {
        Ok(request) => answer(&request, &requester, config),
        Err(refusal) => Ok((
            refusal_lines(refusal.reason, Some(refusal.code)),
            EXIT_REFUSED,
            Vec::new(),
        )),
    }?;
    output::answer(&answer.0)?;
    let mut written = Ok(());
    for problem in &answer.2 {
        written = written.and(output::error_line(format_args!("hobnix: {problem}")));
    }
    Ok(output::exit_with(written, answer.1))
}

/// The lines, the exit code and the problems of the start that did not stop the job.
type Answer = (String, u8, Vec<String>);

fn answer(request: &Request<'_>, requester: &Requester, config: &Config) -> Result<Answer> {
    let name = if request.is_remove {
        "ssh-key remove"
    } else {
        "ssh-key add"
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let input = if request.is_remove {
        json!({"id": request.argument})
    } else {
        json!({"key": request.argument})
    };
    let host = Host::from_config(config);
    let plan = match operation.plan(requester, &input, &host) {
        Ok(plan) => plan,
        Err(error) => return Ok((refused_lines(&error), EXIT_REFUSED, Vec::new())),
    };
    if !request.is_start {
        return Ok((plan_lines(request, &plan), EXIT_OK, Vec::new()));
    }
    if plan.confirm.is_some() && request.confirm != CONFIRM_WORD {
        let reason = "type the word to confirm: remove";
        return Ok((
            refusal_lines(reason, Some("confirm.missing")),
            EXIT_REFUSED,
            Vec::new(),
        ));
    }
    Ok(start(&operation, requester, &input, &plan, &host, config))
}

/// The lines of the plan: heading, step, the notes, the command, the warning with the word to type, `long no`.
fn plan_lines(request: &Request<'_>, plan: &Plan<Value>) -> String {
    let fact = |key: &str| {
        plan.facts
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let action = if request.is_remove { "remove" } else { "add" };
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\t{}", fact("heading")),
    ];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    lines.push(format!("command\ths ssh-key {action}"));
    if let Some(word) = &plan.confirm {
        lines.push(format!("danger\t{}", fact("danger")));
        lines.push(format!("confirm_name\t{word}"));
    }
    lines.push("long\tno".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

/// Does the change in this process, under the lock of machine.toml (ADR 0046 C5), and gives the answer of the script.
fn start(
    operation: &ops::Operation,
    requester: &Requester,
    input: &Value,
    plan: &Plan<Value>,
    host: &Host,
    config: &Config,
) -> Answer {
    // the same kernel locks as the shell commands (ADR 0038 JR6), so a shell command and a core change exclude each other
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host,
    };
    match operation.run_inline(requester, input, host, &locker) {
        Ok(()) => {
            let effect = plan.notes.first().map_or("", String::as_str);
            let lines = format!("status\tdone\nnote\tIt is in machine.toml. {effect}\n");
            (lines, EXIT_OK, Vec::new())
        }
        Err(error) => {
            // a refusal while the change ran is `ssh.failed`, as the script answers when ssh-key.sh refuses (a lock that is held says so)
            let held = error
                .source()
                .is_some_and(|cause| cause.downcast_ref::<Busy>().is_some());
            let code = if held {
                "job.busy"
            } else {
                KeyRefusal::Failed.code()
            };
            let reason = error
                .message()
                .lines()
                .next()
                .unwrap_or_default()
                .to_string();
            (refusal_lines(&reason, Some(code)), EXIT_REFUSED, Vec::new())
        }
    }
}

/// `status refused`, the reason and the code, as `refuse_code` writes them.
fn refusal_lines(reason: &str, code: Option<&str>) -> String {
    let mut lines = vec!["status\trefused".to_string(), format!("reason\t{reason}")];
    lines.extend(code.map(|code| format!("code\t{code}")));
    lines.into_iter().map(|line| line + "\n").collect()
}

/// The lines of a refusal of the operation: the code of a key refusal, of a held lock or of a job that could not be started.
fn refused_lines(error: &Error) -> String {
    let cause = error.source();
    let code = if let Some(refusal) = cause.and_then(|cause| cause.downcast_ref::<KeyRefusal>()) {
        Some(refusal.code())
    } else if cause.is_some_and(|cause| cause.downcast_ref::<Busy>().is_some()) {
        Some("job.busy")
    } else if matches!(error, Error::Failed(_)) {
        Some("job.start-failed")
    } else {
        None
    };
    refusal_lines(error.message().lines().next().unwrap_or_default(), code)
}

#[cfg(test)]
mod tests;

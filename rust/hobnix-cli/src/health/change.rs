//! `hobnix health plan|start ack <id> [--for <time>] [--note <text>] | unack <id> | resume`: the changes `health ack`, `health unack` and
//! `health resume`, answered with the lines of `hs sys health plan|start` (scripts/health-change.sh). The checks come in the order of the
//! script, and so do the lines and the exit codes. `start` does the change in this process (ADR 0046 C5).

use crate::ct::requester;
use crate::output;
use hobnix_core::locks::Busy;
use hobnix_core::ops::{self, HealthRefusal, Plan, Requester, check_for, check_id, check_note};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Value, json};
use std::error::Error as _;

/// What the words ask for.
struct Request {
    is_start: bool,
    action: &'static str,
    id: String,
    duration: String,
    note: String,
}

/// The checks of health-change.sh before it reads the problems, in its order. `args` = everything after `health`.
fn parse(args: &[String]) -> std::result::Result<Request, HealthRefusal> {
    let word = |index: usize| args.get(index).map_or("", String::as_str);
    let action = match word(1) {
        "ack" => "ack",
        "unack" => "unack",
        "resume" => "resume",
        _ => return Err(HealthRefusal::ActionUnknown),
    };
    let rest = args.get(2..).unwrap_or_default();
    let mut request = Request {
        is_start: word(0) == "start",
        action,
        id: String::new(),
        duration: String::new(),
        note: String::new(),
    };
    if action == "resume" {
        return if rest.is_empty() {
            Ok(request)
        } else {
            Err(HealthRefusal::ArgsUnexpected)
        };
    }
    let id = rest.first().map_or("", String::as_str);
    if id.is_empty() {
        return Err(HealthRefusal::IdMissing);
    }
    id.clone_into(&mut request.id);
    let mut options = rest.get(1..).unwrap_or_default().iter();
    if action == "ack" {
        while let Some(option) = options.next() {
            let value = options.next();
            match (option.as_str(), value) {
                ("--for", Some(text)) if !text.is_empty() && check_for(text).is_ok() => {
                    text.clone_into(&mut request.duration);
                }
                ("--for", _) => return Err(HealthRefusal::ForInvalid),
                ("--note", Some(text)) if check_note(text).is_ok() => {
                    text.clone_into(&mut request.note);
                }
                ("--note", _) => return Err(HealthRefusal::NoteInvalid),
                _ => return Err(HealthRefusal::ArgsUnexpected),
            }
        }
    }
    if options.next().is_some() {
        return Err(HealthRefusal::ArgsUnexpected);
    }
    check_id(&request.id)?;
    Ok(request)
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let (lines, code) = match parse(args) {
        Ok(request) => answer(&request, config)?,
        Err(refusal) => (
            refusal_lines(&refusal.reason(), Some(refusal.code())),
            EXIT_REFUSED,
        ),
    };
    output::answer(&lines)?;
    Ok(code)
}

fn answer(request: &Request, config: &Config) -> Result<(String, u8)> {
    let name = format!("health {}", request.action);
    let operation =
        ops::find(&name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let input = match request.action {
        "ack" => json!({"id": request.id, "for": request.duration, "note": request.note}),
        "unack" => json!({"id": request.id}),
        _ => json!({}),
    };
    let requester = requester(|variable| std::env::var(variable).ok());
    let host = Host::from_config(config);
    let plan = match operation.plan(&requester, &input, &host) {
        Ok(plan) => plan,
        Err(error) => return Ok((refused_lines(&error), EXIT_REFUSED)),
    };
    if request.is_start {
        return Ok(start(&operation, &requester, &input, &host, config));
    }
    Ok((plan_lines(&plan), EXIT_OK))
}

/// The lines of the plan: heading, steps, notes, the command, `long no`.
fn plan_lines(plan: &Plan<Value>) -> String {
    let fact = |key: &str| {
        plan.facts
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\t{}", fact("heading")),
    ];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    lines.push(format!("command\t{}", fact("command")));
    lines.push("long\tno".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

/// Does the change in this process and gives the answer of the script: `status done`, or `status refused` and the reason without a code.
fn start(
    operation: &ops::Operation,
    requester: &Requester,
    input: &Value,
    host: &Host,
    config: &Config,
) -> (String, u8) {
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host,
    };
    match operation.run_inline(requester, input, host, &locker) {
        Ok(()) => ("status\tdone\n".to_string(), EXIT_OK),
        Err(error) => (
            format!(
                "status\trefused\nreason\t{}\n",
                error.message().lines().next().unwrap_or_default()
            ),
            EXIT_REFUSED,
        ),
    }
}

/// `status refused`, the reason and the code, as `refuse_code` writes them.
fn refusal_lines(reason: &str, code: Option<&str>) -> String {
    let mut lines = vec!["status\trefused".to_string(), format!("reason\t{reason}")];
    lines.extend(code.map(|code| format!("code\t{code}")));
    lines.into_iter().map(|line| line + "\n").collect()
}

/// The lines of a refusal of the plan.
fn refused_lines(error: &Error) -> String {
    let cause = error.source();
    let code = if let Some(refusal) = cause.and_then(|cause| cause.downcast_ref::<HealthRefusal>())
    {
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

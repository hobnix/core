//! `hobnix expiry --list`: calls the operation `expiry list` and writes its `hs sys expiry list` lines (`--list` of scripts/expiry.sh, which the
//! row keeps as its fallback). `hobnix expiry plan|start add|remove ...` are the changes `expiry add` and `expiry remove`, answered with the
//! lines of `hs sys expiry plan|start` (scripts/expiry-change.sh): the checks come in its order, and so do the lines and the exit codes.

use crate::ct::requester;
use crate::output;
use hobnix_core::locks::Busy;
use hobnix_core::ops::{self, ExpiryRefusal, Plan, Requester, check_date, check_name, check_renew};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value, json};
use std::error::Error as _;

const USAGE: &str = "usage: hobnix expiry --list | plan|start add <name> --date <YYYY-MM-DD> [--renew <text>] | remove <name>";
/// The exit code of `needs`: something is missing.
const EXIT_NEEDS: u8 = 2;

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    match args.first().map(String::as_str) {
        Some("--list") => list(config),
        Some("plan" | "start") => change(args, config),
        _ => Err(Error::refused(USAGE)),
    }
}

fn list(config: &Config) -> Result<u8> {
    let operation = ops::find("expiry list")
        .ok_or_else(|| Error::failed("there is no operation expiry list"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

/// What the words ask for.
struct Request {
    is_start: bool,
    is_add: bool,
    name: String,
    date: String,
    renew: String,
}

/// A refusal of the words, or the need of a date.
enum Stop {
    Refused(ExpiryRefusal),
    NeedsDate,
}

/// The checks of expiry-change.sh before it reads the list, in its order. `args` = everything after `expiry`.
fn parse(args: &[String]) -> std::result::Result<Request, Stop> {
    let word = |index: usize| args.get(index).map_or("", String::as_str);
    let is_add = match word(1) {
        "add" => true,
        "remove" => false,
        _ => return Err(Stop::Refused(ExpiryRefusal::ActionUnknown)),
    };
    let name = word(2);
    if name.is_empty() {
        return Err(Stop::Refused(ExpiryRefusal::NameMissing));
    }
    check_name(name).map_err(Stop::Refused)?;
    let (mut date, mut renew) = (String::new(), String::new());
    let rest = args.get(3..).unwrap_or_default();
    if is_add {
        let mut index = 0;
        while let Some(option) = rest.get(index) {
            let value = rest.get(index + 1);
            match option.as_str() {
                "--date" => {
                    date.clone_from(
                        value.ok_or(Stop::Refused(ExpiryRefusal::ValueMissing("--date")))?,
                    );
                }
                "--renew" => {
                    renew.clone_from(
                        value.ok_or(Stop::Refused(ExpiryRefusal::ValueMissing("--renew")))?,
                    );
                }
                other => {
                    return Err(Stop::Refused(ExpiryRefusal::OptionUnknown(
                        other.to_string(),
                    )));
                }
            }
            index += 2;
        }
        if date.is_empty() {
            return Err(Stop::NeedsDate);
        }
        check_date(&date).map_err(Stop::Refused)?;
        check_renew(&renew).map_err(Stop::Refused)?;
    } else if !rest.is_empty() {
        return Err(Stop::Refused(ExpiryRefusal::ArgsUnexpected));
    }
    Ok(Request {
        is_start: word(0) == "start",
        is_add,
        name: name.to_string(),
        date,
        renew,
    })
}

fn change(args: &[String], config: &Config) -> Result<u8> {
    let (lines, code) = match parse(args) {
        Ok(request) => answer(&request, config)?,
        Err(Stop::NeedsDate) => ("status\tneeds\nneeds\tdate\n".to_string(), EXIT_NEEDS),
        Err(Stop::Refused(refusal)) => (
            refusal_lines(&refusal.reason(), Some(refusal.code())),
            EXIT_REFUSED,
        ),
    };
    output::answer(&lines)?;
    Ok(code)
}

fn answer(request: &Request, config: &Config) -> Result<(String, u8)> {
    let name = if request.is_add {
        "expiry add"
    } else {
        "expiry remove"
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let input = if request.is_add {
        json!({"name": request.name, "date": request.date, "renew": request.renew})
    } else {
        json!({"name": request.name})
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

/// The lines of the plan: heading, steps, the warning, the notes, the command, `long no`.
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
    if !fact("warn").is_empty() {
        lines.push(format!("warn\t{}", fact("warn")));
    }
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    lines.push(format!("command\t{}", fact("command")));
    lines.push("long\tno".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

/// Writes the change in this process (a quick change of one file, ADR 0046 C5) and gives the answer of the script.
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
        // `status refused` and the reason, with no code: what expiry.sh said last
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
    let code = if let Some(refusal) = cause.and_then(|cause| cause.downcast_ref::<ExpiryRefusal>())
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

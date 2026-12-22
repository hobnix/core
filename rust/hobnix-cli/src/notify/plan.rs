//! `hobnix notify plan add|set|remove|test|migrate ...`: what a change of a notification channel would do, answered with the lines of
//! `hs sys notify plan` (scripts/notify-change.sh): the checks come in the order of the script, and so do the lines and the exit codes. The
//! secret is the first line of the input (never an argument or a variable); it is not printed. Only the plan is ported: the start stays on the
//! script until the channel files are written here.

use crate::output;
use hobnix_core::ops::{
    NotifyAction, NotifyPlan, NotifyRequest, PlanStop, check_options, is_channel_name, plan_notify,
};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Result, Secret};
use std::io::BufRead as _;

/// The exit code of `needs`: something is missing.
const EXIT_NEEDS: u8 = 2;

/// `refuse_code` of the script: `status refused`, the reason and the code.
pub(super) fn refusal(code: &str, reason: &str) -> (String, u8) {
    (
        format!("status\trefused\nreason\t{reason}\ncode\t{code}\n"),
        EXIT_REFUSED,
    )
}

type Stop = (String, u8);

/// The value of a flag that needs one.
fn value_of(flag: &str, value: Option<&String>) -> std::result::Result<String, Stop> {
    value
        .cloned()
        .ok_or_else(|| refusal("notify.value-missing", &format!("{flag} needs a value")))
}

/// The flags that carry one plain value into a field of the request.
fn plain_value(
    request: &mut NotifyRequest,
    flag: &str,
    value: Option<&String>,
) -> std::result::Result<bool, Stop> {
    match flag {
        "--provider" => {
            if request.action != NotifyAction::Add {
                return Err(refusal(
                    "notify.provider-fixed",
                    "the provider of a channel cannot be changed",
                ));
            }
            request.provider = value_of(flag, value)?;
        }
        "--min-priority" => request.min_priority = value_of(flag, value)?,
        "--quiet" => request.quiet = value_of(flag, value)?,
        "--enabled" => request.enabled = value_of(flag, value)?,
        "--categories" => request.categories = value_of(flag, value)?,
        _ => return Ok(false),
    }
    Ok(true)
}

/// The words of the options of an `add` or `set`, as the loop of the script reads them.
fn options(request: &mut NotifyRequest, words: &[String]) -> std::result::Result<String, Stop> {
    let mut confirm = String::new();
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        let value = rest.next();
        if plain_value(request, word, value)? {
            continue;
        }
        match (word.as_str(), value) {
            ("--set", Some(pair)) if pair.contains('=') => request.sets.push(pair.clone()),
            ("--set", _) => return Err(refusal("notify.set-invalid", "--set needs key=value")),
            ("--secret", Some(key)) if !key.is_empty() => request.secrets.push(key.clone()),
            ("--secret", _) => {
                return Err(refusal(
                    "notify.value-missing",
                    "--secret needs a setting name",
                ));
            }
            ("--confirm", Some(word)) => word.clone_into(&mut confirm),
            ("--confirm", None) => {
                return Err(refusal("confirm.missing", "--confirm needs a value"));
            }
            (other, _) => {
                return Err(refusal(
                    "option.unknown",
                    &format!("unknown option {other}"),
                ));
            }
        }
    }
    Ok(confirm)
}

/// The request from the words after `notify`, up to the checks that need no read.
fn parse(args: &[String]) -> std::result::Result<(NotifyRequest, String), (String, u8)> {
    let word = |index: usize| args.get(index).map_or("", String::as_str);
    let action = match word(1) {
        "add" => NotifyAction::Add,
        "set" => NotifyAction::Set,
        "remove" => NotifyAction::Remove,
        "test" => NotifyAction::Test,
        "migrate" => NotifyAction::Migrate,
        _ => {
            return Err(refusal(
                "action.unknown",
                "unknown action (add, set, remove, test or migrate)",
            ));
        }
    };
    let (name, first_option) = if action == NotifyAction::Migrate {
        (String::new(), 2)
    } else {
        if word(2).is_empty() {
            return Err(refusal("notify.name-missing", "a channel name is needed"));
        }
        (word(2).to_string(), 3)
    };
    if action != NotifyAction::Migrate && !is_channel_name(&name) {
        return Err(refusal(
            "name.invalid",
            "invalid name (lower case letters, digits and dashes, at most 31)",
        ));
    }
    let mut request = NotifyRequest {
        action,
        name,
        provider: String::new(),
        min_priority: String::new(),
        quiet: String::new(),
        enabled: String::new(),
        categories: String::new(),
        sets: Vec::new(),
        secrets: Vec::new(),
        secret: None,
    };
    let confirm = options(&mut request, args.get(first_option..).unwrap_or_default())?;
    if let Some(stop) = check_options(&request) {
        return Err(stop_lines(&stop));
    }
    Ok((request, confirm))
}

/// The first line of the input without carriage returns: `IFS= read -r secret || true; secret=${secret//$'\r'/}`.
fn read_secret() -> Secret {
    let mut line = String::new();
    // an input that cannot be read is no secret
    drop(std::io::stdin().lock().read_line(&mut line));
    let line = line.strip_suffix('\n').unwrap_or(&line);
    Secret::new(line.replace('\r', ""))
}

fn stop_lines(stop: &PlanStop) -> (String, u8) {
    match stop {
        PlanStop::Refused { code, reason } => refusal(code, reason),
        PlanStop::Needs(what) => (format!("status\tneeds\nneeds\t{what}\n"), EXIT_NEEDS),
    }
}

/// The lines of an allowed plan.
fn plan_lines(plan: &NotifyPlan) -> String {
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\t{}", plan.heading),
    ];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    if let Some(danger) = &plan.danger {
        lines.push(format!("danger\t{danger}"));
    }
    if let Some(name) = &plan.confirm_name {
        lines.push(format!("confirm_name\t{name}"));
    }
    lines.push(format!("command\t{}", plan.command));
    lines.push("long\tno".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let (lines, code) = match parse(args) {
        Err(answer) => answer,
        Ok((mut request, confirm)) => {
            if !request.secrets.is_empty() {
                request.secret = Some(read_secret());
            }
            match plan_notify(&Host::from_config(config), &request) {
                Ok(_) if args.first().map(String::as_str) == Some("start") => {
                    super::start::run(&request, &confirm, config)
                }
                Ok(plan) => (plan_lines(&plan), EXIT_OK),
                Err(stop) => stop_lines(&stop),
            }
        }
    };
    output::answer(&lines)?;
    Ok(code)
}

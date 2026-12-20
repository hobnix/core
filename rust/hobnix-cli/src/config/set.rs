//! `hobnix config plan|start set <key> <value> [--confirm <name>]`: the operation `config set`, answered as `hs sys config plan|start set`
//! does (scripts/config-change.sh, which the rows keep as their fallback). It runs inline (ADR 0046 C5): `start` answers `status done` itself.
//! The other actions (`apply`, `sync`, `migrate`) and any call this does not parse are handed to the script, which does them as before.

use crate::ct::requester;
use crate::output;
use hobnix_core::locks::Busy;
use hobnix_core::ops::{self, ConfigRefusal, Plan};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host, SystemError, hand_off};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Value, json};
use std::error::Error as _;

const NAME: &str = "config set";
const SCRIPT: &str = "config-change.sh";

/// What was asked of `set`.
struct Request<'a> {
    is_start: bool,
    key: &'a str,
    value: &'a str,
    confirm: Option<&'a str>,
}

/// A refusal before the operation is asked.
struct Early(&'static str, String);

/// The arguments of `plan|start set <key> <value> [--confirm <name>]`, checked in the order of the script.
fn parse(args: &[String]) -> std::result::Result<Request<'_>, Early> {
    let word = |index: usize| args.get(index).map_or("", String::as_str);
    if args.len() < 4 {
        return Err(Early(
            "config.args-invalid",
            "set needs a key and a value".to_string(),
        ));
    }
    let mut confirm = None;
    let mut rest = args.get(4..).unwrap_or_default().iter();
    while let Some(option) = rest.next() {
        if option != "--confirm" {
            return Err(Early("option.unknown", format!("unknown option {option}")));
        }
        let Some(name) = rest.next() else {
            return Err(Early(
                "confirm.missing",
                "--confirm needs a value".to_string(),
            ));
        };
        confirm = Some(name.as_str());
    }
    Ok(Request {
        is_start: word(0) == "start",
        key: word(2),
        value: word(3),
        confirm,
    })
}

/// Whether the arguments are a call of `set` (the action word), the only one that is answered here.
pub(super) fn is_set(args: &[String]) -> bool {
    args.get(1).map(String::as_str) == Some("set")
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let request = match parse(args) {
        Ok(request) => request,
        Err(Early(code, reason)) => return refused(&reason, Some(code)),
    };
    let operation =
        ops::find(NAME).ok_or_else(|| Error::failed(format!("there is no operation {NAME}")))?;
    let host = Host::from_config(config);
    let requester = requester(|variable| std::env::var(variable).ok());
    let input = json!({"key": request.key, "value": request.value, "confirm": request.confirm});
    let outcome = if request.is_start {
        let locker = KernelLocker {
            paths: config.lock_paths(),
            host: &host,
        };
        operation
            .run_inline(&requester, &input, &host, &locker)
            .map(|()| None)
    } else {
        operation.plan(&requester, &input, &host).map(Some)
    };
    match outcome {
        Ok(Some(plan)) => plan_lines(&request, &plan),
        Ok(None) => {
            output::answer("status\tdone\n")?;
            Ok(EXIT_OK)
        }
        Err(error) => failure(&error),
    }
}

/// A runtime setting, `apply`, `sync` or `migrate`: the script does what it did before. This returns only when it could not be started.
pub(super) fn hand_off_to_script(config: &Config, args: &[String]) -> SystemError {
    let script = config
        .script_path(SCRIPT)
        .map_or_else(|| SCRIPT.to_string(), |path| path.display().to_string());
    let mut arguments = vec![script];
    arguments.extend(args.iter().cloned());
    hand_off(config, "bash", &arguments)
}

/// `shq`: the text as one shell word, in single quotes only when it has a space, a tab or a quote.
pub(super) fn shell_word(text: &str) -> String {
    if text.contains([' ', '\t', '\'']) {
        format!("'{}'", text.replace('\'', "'\\''"))
    } else {
        text.to_string()
    }
}

/// The warnings, dangers and notes of the option, each as `kind<TAB>text`.
fn extra_lines(plan: &Plan<Value>) -> Vec<String> {
    let extra = plan
        .facts
        .get("lines")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    extra
        .iter()
        .map(|line| {
            let text = |name: &str| line.get(name).and_then(Value::as_str).unwrap_or_default();
            format!("{}\t{}", text("kind"), text("text"))
        })
        .collect()
}

/// The lines of the script, in its order. A line of machine.toml: heading, step, the lines of the option (not for off), command, the check
/// step. A runtime setting: heading, step, command, the lines of the option (also for off).
fn plan_lines(request: &Request<'_>, plan: &Plan<Value>) -> Result<u8> {
    let (key, value) = (request.key, request.value);
    let is_off = value.is_empty();
    let is_setting = plan.facts.get("is_setting").and_then(Value::as_bool) == Some(true);
    let step = |index: usize| {
        plan.steps
            .get(index)
            .map(|text| format!("step\t{text}"))
            .unwrap_or_default()
    };
    let (heading, command) = if is_off {
        (
            format!("switch off {key}"),
            format!("hs sys config start set {key} \"\""),
        )
    } else {
        (
            format!("set {key}"),
            format!("hs sys config start set {key} {}", shell_word(value)),
        )
    };
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\t{heading}"),
        step(0),
    ];
    if is_setting {
        lines.push(format!("command\t{command}"));
        lines.extend(extra_lines(plan));
    } else {
        if !is_off {
            lines.extend(extra_lines(plan));
        }
        lines.push(format!("command\t{command}"));
        lines.push(step(1));
    }
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    lines.push("long\tno".to_string());
    output::answer(
        &lines
            .into_iter()
            .map(|line| line + "\n")
            .collect::<String>(),
    )?;
    Ok(EXIT_OK)
}

pub(super) fn failure(error: &Error) -> Result<u8> {
    if error
        .source()
        .is_some_and(|cause| cause.downcast_ref::<Busy>().is_some())
    {
        return refused(error.message(), None);
    }
    match ConfigRefusal::of(error) {
        Some(reason) => refused(error.message(), Some(reason.code())),
        None => Err(Error::failed(error.message().to_string())),
    }
}

pub(super) fn refused(reason: &str, code: Option<&str>) -> Result<u8> {
    let code_line = code.map_or_else(String::new, |code| format!("code\t{code}\n"));
    output::answer(&format!("status\trefused\nreason\t{reason}\n{code_line}"))?;
    Ok(EXIT_REFUSED)
}

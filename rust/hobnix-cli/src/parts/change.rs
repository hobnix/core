//! `hobnix parts plan|start enable|disable <part>`: the operation `parts switch`, answered as `hs sys parts plan|start` does
//! (scripts/part-change.sh, which the rows keep as their fallback). It runs inline (ADR 0046 C5): `start` answers `status done` itself.
//! An extension is switched by `hs ext`, which starts programs: the front hands that to the script, which does it as before.

use crate::ct::requester;
use crate::output;
use hobnix_core::locks::Busy;
use hobnix_core::ops::{self, Plan, SwitchAction, SwitchRefusal};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host, hand_off};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Value, json};
use std::error::Error as _;

const USAGE: &str = "usage: hobnix parts plan|start enable|disable <part>";
const NAME: &str = "parts switch";
const SCRIPT: &str = "part-change.sh";

/// What was asked, checked in the order of the script.
struct Request<'a> {
    verb: &'a str,
    action: SwitchAction,
    part: &'a str,
}

/// A refusal before the operation is asked: the code of the catalogue and the sentence.
struct Early(&'static str, &'static str);

fn parse(args: &[String]) -> std::result::Result<Request<'_>, Early> {
    let word = |index: usize| args.get(index).map_or("", String::as_str);
    let Some(action) = SwitchAction::parse(word(1)) else {
        return Err(Early(
            "action.unknown",
            "unknown action (enable or disable)",
        ));
    };
    if !ops::is_part_name(word(2)) {
        return Err(Early("name.invalid", "not a part name"));
    }
    if args.len() != 3 {
        return Err(Early("args.unexpected", "unexpected extra arguments"));
    }
    Ok(Request {
        verb: word(0),
        action,
        part: word(2),
    })
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    if !matches!(args.first().map(String::as_str), Some("plan" | "start")) {
        return Err(Error::refused(USAGE));
    }
    let request = match parse(args) {
        Ok(request) => request,
        Err(Early(code, reason)) => return refused(reason, Some(code), None),
    };
    let operation =
        ops::find(NAME).ok_or_else(|| Error::failed(format!("there is no operation {NAME}")))?;
    let host = Host::from_config(config);
    let requester = requester(|variable| std::env::var(variable).ok());
    let input = json!({
        "action": request.action.word(),
        "part": request.part,
    });
    let outcome = if request.verb == "plan" {
        operation.plan(&requester, &input, &host).map(Some)
    } else {
        let locker = KernelLocker {
            paths: config.lock_paths(),
            host: &host,
        };
        operation
            .run_inline(&requester, &input, &host, &locker)
            .map(|()| None)
    };
    match outcome {
        Ok(Some(plan)) => plan_lines(&request, &plan),
        Ok(None) => {
            output::answer("status\tdone\n")?;
            Ok(EXIT_OK)
        }
        Err(error) if SwitchRefusal::of(&error) == Some(SwitchRefusal::Extension) => {
            Err(hand_off_to_script(config, args).into())
        }
        Err(error) => failure(&error),
    }
}

/// An extension: the script does what it did before. This returns only when the script could not be started.
fn hand_off_to_script(config: &Config, args: &[String]) -> hobnix_core::system::SystemError {
    let script = config
        .script_path(SCRIPT)
        .map_or_else(|| SCRIPT.to_string(), |path| path.display().to_string());
    let mut arguments = vec![script];
    arguments.extend(args.iter().cloned());
    hand_off(config, "bash", &arguments)
}

/// The lines of the script, in its order: the heading, the step, what a person should know, the command, `long no`.
fn plan_lines(request: &Request<'_>, plan: &Plan<Value>) -> Result<u8> {
    let part = request.part;
    let on = request.action == SwitchAction::Enable;
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\tswitch {part} {}", if on { "on" } else { "off" }),
    ];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    let is_pending = plan.facts.get("is_pending").and_then(Value::as_bool) == Some(true);
    let brings_module = plan.facts.get("brings_module").and_then(Value::as_bool) == Some(true);
    if brings_module && !is_pending {
        lines.push(format!(
            "warn\t{part} brings a NixOS module: the change needs a rebuild."
        ));
    }
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    if let Some(name) = &plan.confirm {
        lines.push("danger\tIts services stop at the next rebuild.".to_string());
        lines.push(format!("confirm_name\t{name}"));
    }
    lines.push(format!(
        "command\tmachine.toml: capabilities {} {part}",
        if on { "enable" } else { "disable" }
    ));
    lines.push("long\tno".to_string());
    output::answer(
        &lines
            .into_iter()
            .map(|line| line + "\n")
            .collect::<String>(),
    )?;
    Ok(EXIT_OK)
}

fn failure(error: &Error) -> Result<u8> {
    if error
        .source()
        .is_some_and(|cause| cause.downcast_ref::<Busy>().is_some())
    {
        return refused(error.message(), None, None);
    }
    let Some(reason) = SwitchRefusal::of(error) else {
        return refused(
            "machine.toml could not be changed",
            Some("part.write-failed"),
            None,
        );
    };
    let (code, fix) = match reason {
        SwitchRefusal::BadAction => ("action.unknown", None),
        SwitchRefusal::BadName => ("name.invalid", None),
        SwitchRefusal::Unknown | SwitchRefusal::Extension => ("part.unknown", None),
        SwitchRefusal::NotSwitchable => ("part.not-switchable", None),
        SwitchRefusal::Pending => ("part.pending", Some("hs rebuild")),
        SwitchRefusal::Already => ("part.already", None),
    };
    refused(error.message(), Some(code), fix)
}

fn refused(reason: &str, code: Option<&str>, fix: Option<&str>) -> Result<u8> {
    let fix_line = fix.map_or_else(String::new, |fix| format!("fix\t{fix}\n"));
    let code_line = code.map_or_else(String::new, |code| format!("code\t{code}\n"));
    output::answer(&format!(
        "status\trefused\nreason\t{reason}\n{fix_line}{code_line}"
    ))?;
    Ok(EXIT_REFUSED)
}

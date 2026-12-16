//! `hobnix setup plan|start wizard-done`: the operation `setup wizard-done`, answered as `hs sys setup plan|start wizard-done` does
//! (scripts/setup-change.sh, which the rows keep as their fallback). It runs inline (ADR 0046 C5): `start` answers `status done` itself.

use crate::ct::requester;
use crate::output;
use hobnix_core::locks::Busy;
use hobnix_core::ops::{self, Operation};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value};
use std::error::Error as _;

const USAGE: &str = "usage: hobnix setup plan|start wizard-done";
const NAME: &str = "setup wizard-done";
/// The reasons of the script, word for word (the catalogue of `scripts/lib/error-codes.tsv` has the codes).
const UNKNOWN_ACTION: &str = "unknown action (wizard-done)";
/// The text of `setup.not-open`.
const NOT_OPEN: &str = "The first-run wizard is not open.";
const CLOSE_FAILED: &str = "the wizard could not be closed";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let Some(verb) = args
        .first()
        .filter(|verb| matches!(verb.as_str(), "plan" | "start"))
    else {
        return Err(Error::refused(USAGE));
    };
    if args.get(1).map(String::as_str) != Some("wizard-done") {
        return refused(UNKNOWN_ACTION, Some("action.unknown"));
    }
    let operation =
        ops::find(NAME).ok_or_else(|| Error::failed(format!("there is no operation {NAME}")))?;
    let host = Host::from_config(config);
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    if verb == "plan" {
        return match operation.plan(&requester, &no_input, &host) {
            Ok(plan) => plan_lines(&plan.steps),
            Err(error) => failure(&error, false),
        };
    }
    match start(&operation, &requester, &no_input, &host, config) {
        Ok(()) => {
            output::answer("status\tdone\n")?;
            Ok(EXIT_OK)
        }
        Err(error) => failure(&error, true),
    }
}

fn start(
    operation: &Operation,
    requester: &ops::Requester,
    input: &Value,
    host: &Host,
    config: &Config,
) -> Result<()> {
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host,
    };
    operation.run_inline(requester, input, host, &locker)
}

fn plan_lines(steps: &[String]) -> Result<u8> {
    let mut lines = vec![
        "status\tok".to_string(),
        "heading\tclose the first-run wizard".to_string(),
    ];
    lines.extend(steps.iter().map(|step| format!("step\t{step}")));
    lines.push("long\tno".to_string());
    output::answer(
        &lines
            .into_iter()
            .map(|line| line + "\n")
            .collect::<String>(),
    )?;
    Ok(EXIT_OK)
}

/// A refusal of the plan or of the start. A wizard that is not open (also one that was closed between the plan and the lock) is
/// `setup.not-open`; a lock that stays taken names itself, without a code; a start that fails is `setup.close-failed`.
fn failure(error: &Error, is_start: bool) -> Result<u8> {
    let busy = error
        .source()
        .is_some_and(|cause| cause.downcast_ref::<Busy>().is_some());
    if busy {
        return refused(error.message(), None);
    }
    if is_start && !matches!(error, Error::Refused(_)) {
        return refused(CLOSE_FAILED, Some("setup.close-failed"));
    }
    refused(NOT_OPEN, Some("setup.not-open"))
}

fn refused(reason: &str, code: Option<&str>) -> Result<u8> {
    let code_line = code.map_or_else(String::new, |code| format!("code\t{code}\n"));
    output::answer(&format!("status\trefused\nreason\t{reason}\n{code_line}"))?;
    Ok(EXIT_REFUSED)
}

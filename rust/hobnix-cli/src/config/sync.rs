//! `hobnix config plan|start sync`: the operation `config sync`, answered as `hs sys config plan|start sync` does (scripts/config-change.sh, which
//! the rows keep as their fallback). It runs inline (ADR 0046 C5): `start` answers `status done` itself. As in the script, the options that became
//! runtime settings are moved out of machine.toml first (`hs config migrate-settings`, which takes the lock itself, so it runs before the change).

use super::set::{failure, refused};
use crate::ct::requester;
use crate::output;
use hobnix_core::ops::{self, Plan};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const NAME: &str = "config sync";

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args.len() != 2 {
        return refused("unexpected extra arguments", Some("args.unexpected"));
    }
    let operation =
        ops::find(NAME).ok_or_else(|| Error::failed(format!("there is no operation {NAME}")))?;
    let host = Host::from_config(config);
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let plan = match operation.plan(&requester, &no_input, &host) {
        Ok(plan) => plan,
        Err(error) => return failure(&error),
    };
    if args.first().map(String::as_str) != Some("start") {
        return plan_lines(&plan);
    }
    // the script moves the runtime settings out first and does not mind when that has nothing to do or fails
    host.scripts().hs_quiet(&["config", "migrate-settings"]);
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host: &host,
    };
    match operation.run_inline(&requester, &no_input, &host, &locker) {
        Ok(()) => {
            output::answer("status\tdone\n")?;
            Ok(EXIT_OK)
        }
        Err(error) => failure(&error),
    }
}

/// The lines of the script: a step for each new option, the note, the command.
fn plan_lines(plan: &Plan<Value>) -> Result<u8> {
    let mut lines = vec![
        "status\tok".to_string(),
        "heading\tput machine.toml in the layout of the example".to_string(),
    ];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    lines.push("command\ths config sync".to_string());
    lines.push("long\tno".to_string());
    output::answer(
        &lines
            .into_iter()
            .map(|line| line + "\n")
            .collect::<String>(),
    )?;
    Ok(EXIT_OK)
}

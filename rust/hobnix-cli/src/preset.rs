//! `hobnix preset --list`, `hobnix preset plan apply <name>` and `hobnix preset start apply <name>`: call the operations `preset list`,
//! `preset plan` and `preset apply` and write their `hs sys preset list`, `plan` and `start` lines (`--list` of scripts/preset.sh and
//! scripts/preset-change.sh, which the rows keep as their fallbacks). `start` runs inline (ADR 0046 C5) and answers `status done` itself. Every
//! other shape of `plan` and `start` is handed to the script with the same words, before anything is changed.

use crate::ct::requester;
use crate::output;
use hobnix_core::locks::Busy;
use hobnix_core::ops::{self, PresetRefusal};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host, SystemError, hand_off};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value, json};

const USAGE: &str = "usage: hobnix preset --list | plan apply <name> | start apply <name>";
const SCRIPT: &str = "preset-change.sh";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let host = Host::from_config(config);
    let requester = requester(|variable| std::env::var(variable).ok());
    match args {
        [word] if word == "--list" => {
            let operation = ops::find("preset list")
                .ok_or_else(|| Error::failed("there is no operation preset list"))?;
            let no_input = Value::Object(Map::new());
            let answer = operation.call(&requester, &no_input, &host)?;
            output::answer(answer.sys_lines())?;
            Ok(EXIT_OK)
        }
        [verb, action, name] if verb == "plan" => {
            let operation = ops::find("preset plan")
                .ok_or_else(|| Error::failed("there is no operation preset plan"))?;
            let input = json!({"action": action, "name": name});
            match operation.call(&requester, &input, &host) {
                Ok(answer) => {
                    output::answer(answer.sys_lines())?;
                    Ok(EXIT_OK)
                }
                Err(error) => {
                    output::answer(&refused_lines(&error))?;
                    Ok(EXIT_REFUSED)
                }
            }
        }
        [verb, action, name] if verb == "start" && action == "apply" => {
            start(config, &host, &requester, name)
        }
        [verb, ..] if verb == "plan" || verb == "start" => {
            Err(Error::failed(hand_to_script(config, args).to_string()))
        }
        _ => Err(Error::refused(USAGE)),
    }
}

/// `start apply <name>`: the operation `preset apply`, inline under the lock of machine.toml. A refusal leaves `status refused` and its
/// code; a lock that stays taken leaves the reason only. Nothing is handed to the script from here: it may have written already.
fn start(config: &Config, host: &Host, requester: &ops::Requester, name: &str) -> Result<u8> {
    let operation = ops::find("preset apply")
        .ok_or_else(|| Error::failed("there is no operation preset apply"))?;
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host,
    };
    let input = json!({"action": "apply", "name": name});
    match operation.run_inline(requester, &input, host, &locker) {
        Ok(()) => {
            output::answer("status\tdone\n")?;
            Ok(EXIT_OK)
        }
        Err(error) if is_refusal(&error) => {
            output::answer(&refused_lines(&error))?;
            Ok(EXIT_REFUSED)
        }
        Err(error) => Err(error),
    }
}

/// A refusal of the operation, of its lock or of the runner (the system changed since the plan).
fn is_refusal(error: &Error) -> bool {
    matches!(error, Error::Refused(_))
        || std::error::Error::source(error)
            .is_some_and(|cause| cause.downcast_ref::<Busy>().is_some())
}

/// The lines of `refuse_code`: `status`, `reason`, `code`.
fn refused_lines(error: &Error) -> String {
    let mut text = format!("status\trefused\nreason\t{}\n", error.message());
    let coded =
        std::error::Error::source(error).and_then(|cause| cause.downcast_ref::<PresetRefusal>());
    if let Some(refusal) = coded {
        text.push_str("code\t");
        text.push_str(refusal.code());
        text.push('\n');
    }
    text
}

/// Replaces this program by the script with the same words. It returns only when that could not be done.
fn hand_to_script(config: &Config, args: &[String]) -> SystemError {
    let script = config
        .script_path(SCRIPT)
        .map_or_else(|| SCRIPT.to_string(), |path| path.display().to_string());
    let mut arguments = vec![script];
    arguments.extend(args.iter().cloned());
    hand_off(config, "bash", &arguments)
}

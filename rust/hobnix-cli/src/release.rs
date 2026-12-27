//! `hobnix release show` and `release plan channel <name>`: call the operations `release show` and `release plan` and write their `hs sys
//! release` lines (`--show` of scripts/release-channel.sh and `plan` of scripts/release-change.sh, which the rows keep as their fallback).
//! A plan that the operation does not answer (another shape of the words, a refusal) is handed to the script with the same words: a plan only
//! reads, and the words of its refusals are the script's. `release start` is the script's alone. Words after `show` are ignored, as the script
//! ignores them.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host, SystemError, hand_off};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value, json};

const SCRIPT: &str = "release-change.sh";

const USAGE: &str = "usage: hobnix release show|plan channel <stable|beta|edge>";

/// The channel of `plan channel <name>`, with any number of `--confirm <word>`, which a plan does not use.
fn planned_channel(args: &[String]) -> Option<&str> {
    let [verb, action, channel, options @ ..] = args else {
        return None;
    };
    let are_confirmations = options
        .chunks(2)
        .all(|pair| matches!(pair, [name, _] if name == "--confirm"));
    (verb == "plan" && action == "channel" && are_confirmations).then_some(channel.as_str())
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

fn plan(args: &[String], config: &Config) -> Result<u8> {
    let Some(channel) = planned_channel(args) else {
        return Err(Error::failed(hand_to_script(config, args).to_string()));
    };
    let operation = ops::find("release plan")
        .ok_or_else(|| Error::failed("there is no operation release plan"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let input = json!({ "channel": channel });
    match operation.call(&requester, &input, &Host::from_config(config)) {
        Ok(answer) => {
            output::answer(answer.sys_lines())?;
            Ok(EXIT_OK)
        }
        Err(Error::Refused(_)) => Err(Error::failed(hand_to_script(config, args).to_string())),
        Err(error) => Err(error),
    }
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args.first().map(String::as_str) == Some("plan") {
        return plan(args, config);
    }
    if args.first().map(String::as_str) != Some("show") {
        return Err(Error::refused(USAGE));
    }
    let operation = ops::find("release show")
        .ok_or_else(|| Error::failed("there is no operation release show"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::planned_channel;

    fn channel(words: &str) -> Option<String> {
        let args: Vec<String> = words.split(' ').map(str::to_string).collect();
        planned_channel(&args).map(str::to_string)
    }

    #[test]
    fn only_the_plain_shapes_of_a_plan_are_answered_here() {
        assert_eq!(channel("plan channel beta"), Some("beta".to_string()));
        assert_eq!(
            channel("plan channel edge --confirm edge"),
            Some("edge".to_string())
        );
        for odd in [
            "plan",
            "plan channel",
            "start channel beta",
            "plan other beta",
            "plan channel beta --confirm",
            "plan channel beta --force x",
            "plan channel beta x",
        ] {
            assert_eq!(channel(odd), None, "{odd}");
        }
    }
}

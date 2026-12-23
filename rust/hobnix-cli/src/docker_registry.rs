//! `hobnix docker-registry`: `--list` calls the operation `docker registries` and writes its `hs sys docker registries` lines (`--list` of
//! scripts/docker-registry-change.sh, which the row keeps as its fallback). `plan add|remove <host> [--user U] [--confirm H]` answers the
//! plan of `hs sys docker-registry plan` (the operation `docker-registry plan`; a plan asks for no token and ignores `--confirm`). Only the
//! plain shapes are answered here; every other call (also every `start`) is handed to the script with the same words, before anything is read.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops::{self, RegistryRefusal};
use hobnix_core::system::{Config, Host, SystemError, hand_off};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value, json};

const SCRIPT: &str = "docker-registry-change.sh";

/// The words of a plan this module answers: the input of `docker-registry plan`. A repeated option counts the last time, as in the script.
fn parse(args: &[String]) -> Option<Value> {
    let [verb, action, host, rest @ ..] = args else {
        return None;
    };
    if verb != "plan" || !matches!(action.as_str(), "add" | "remove") {
        return None;
    }
    let mut input = Map::new();
    input.insert("action".to_string(), json!(action));
    input.insert("host".to_string(), json!(host));
    let mut options = rest.iter();
    while let Some(option) = options.next() {
        let value = options.next()?;
        match option.as_str() {
            "--user" | "--confirm" => {
                input.insert(option.trim_start_matches("--").to_string(), json!(value));
            }
            _ => return None,
        }
    }
    Some(Value::Object(input))
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let requester = requester(|variable| std::env::var(variable).ok());
    let host = Host::from_config(config);
    if matches!(args, [word] if word == "--list") {
        let operation = ops::find("docker registries")
            .ok_or_else(|| Error::failed("there is no operation docker registries"))?;
        let answer = operation.call(&requester, &Value::Object(Map::new()), &host)?;
        output::answer(answer.sys_lines())?;
        return Ok(EXIT_OK);
    }
    let Some(input) = parse(args) else {
        return Err(Error::failed(hand_to_script(config, args).to_string()));
    };
    let operation = ops::find("docker-registry plan")
        .ok_or_else(|| Error::failed("there is no operation docker-registry plan"))?;
    match operation.call(&requester, &input, &host) {
        Ok(answer) => {
            output::answer(answer.sys_lines())?;
            Ok(EXIT_OK)
        }
        Err(error @ Error::Refused(_)) => {
            output::answer(&refused_lines(&error))?;
            Ok(EXIT_REFUSED)
        }
        Err(error) => Err(error),
    }
}

/// The lines of `refuse_code`: `status`, `reason`, `fix` (for a code that has one) and `code`.
fn refused_lines(error: &Error) -> String {
    let mut text = format!("status\trefused\nreason\t{}\n", error.message());
    let coded =
        std::error::Error::source(error).and_then(|cause| cause.downcast_ref::<RegistryRefusal>());
    if let Some(refusal) = coded {
        if let Some(fix) = refusal.fix() {
            text.push_str("fix\t");
            text.push_str(fix);
            text.push('\n');
        }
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

#[cfg(test)]
mod tests {
    use super::parse;
    use serde_json::json;

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn the_plain_shapes_are_read_and_the_last_of_a_repeated_option_counts() {
        assert_eq!(
            parse(&words("plan add ghcr.io --user a --confirm x --user b")),
            Some(json!({"action": "add", "host": "ghcr.io", "user": "b", "confirm": "x"}))
        );
        assert_eq!(
            parse(&words("plan remove ghcr.io")),
            Some(json!({"action": "remove", "host": "ghcr.io"}))
        );
    }

    #[test]
    fn everything_else_is_the_scripts() {
        for odd in [
            "plan",
            "plan add",
            "start add ghcr.io --user a",
            "plan frobnicate ghcr.io",
            "plan add ghcr.io --user",
            "plan add ghcr.io --evil x",
            "plan add ghcr.io x",
        ] {
            assert_eq!(parse(&words(odd)), None, "{odd}");
        }
    }
}

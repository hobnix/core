//! `hobnix token plan <create|revoke> <name> [--role R] [--days N] [--by U] [--cap R] [--confirm N]`: the plan of an API token change, with
//! the lines of `hs sys token plan` (scripts/token-change.sh). `start` is not answered here: that row stays on the script.
//!
//! Only the plain shapes are answered: the action, a name, and options that each have their value. Every other call (a missing name or
//! value, an unknown option or action) is handed to the script with the same words, which refuses it or answers as before.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops::{self, TokenRefusal};
use hobnix_core::system::{Config, Host, SystemError, hand_off};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value, json};

const SCRIPT: &str = "token-change.sh";

/// The words of a call this module answers: the input of the operation `token plan`. A repeated option counts the last time, as in the
/// script; `--confirm` is read and ignored (a plan asks for no confirmation).
fn parse(args: &[String]) -> Option<Value> {
    let [verb, action, name, rest @ ..] = args else {
        return None;
    };
    if verb != "plan" || !matches!(action.as_str(), "create" | "revoke") {
        return None;
    }
    let mut input = Map::new();
    input.insert("action".to_string(), json!(action));
    input.insert("name".to_string(), json!(name));
    let mut options = rest.iter();
    while let Some(option) = options.next() {
        let value = options.next()?;
        match option.as_str() {
            "--role" | "--days" | "--by" | "--cap" => {
                input.insert(option.trim_start_matches("--").to_string(), json!(value));
            }
            "--confirm" => {}
            _ => return None,
        }
    }
    Some(Value::Object(input))
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let Some(input) = parse(args) else {
        return Err(Error::failed(hand_to_script(config, args).to_string()));
    };
    let requester = requester(|variable| std::env::var(variable).ok());
    let operation =
        ops::find("token plan").ok_or_else(|| Error::failed("there is no operation token plan"))?;
    match operation.call(&requester, &input, &Host::from_config(config)) {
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

/// The lines of `refuse_code`: `status`, `reason`, `code`.
fn refused_lines(error: &Error) -> String {
    let mut text = format!("status\trefused\nreason\t{}\n", error.message());
    let coded =
        std::error::Error::source(error).and_then(|cause| cause.downcast_ref::<TokenRefusal>());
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
            parse(&words(
                "plan create dash --role admin --days 7 --by anna --cap viewer --confirm x --days 9"
            )),
            Some(
                json!({"action": "create", "name": "dash", "role": "admin", "days": "9", "by": "anna", "cap": "viewer"})
            )
        );
        assert_eq!(
            parse(&words("plan revoke dash")),
            Some(json!({"action": "revoke", "name": "dash"}))
        );
    }

    #[test]
    fn everything_else_is_the_scripts() {
        for odd in [
            "plan",
            "plan create",
            "start create dash",
            "plan frobnicate dash",
            "plan create dash --role",
            "plan create dash --evil x",
            "plan create dash x",
        ] {
            assert_eq!(parse(&words(odd)), None, "{odd}");
        }
    }
}

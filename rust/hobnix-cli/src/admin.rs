//! `hobnix admin plan <action> [--seconds N]`: the plan of an admin chore, with the lines of `hs sys admin plan` (scripts/admin-change.sh).
//! `start` is not answered here: that row stays on the script.
//!
//! Only the plain shapes are answered: one of the four actions, and for `fans-clean` the option `--seconds` with its value. Every other
//! call is handed to the script with the same words, which refuses it or answers as before.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops::{self, AdminRefusal};
use hobnix_core::system::{Config, Host, SystemError, hand_off};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::json;

const SCRIPT: &str = "admin-change.sh";

/// The words of a call this module answers: the action and the seconds as they were typed.
fn parse(args: &[String]) -> Option<(&str, Option<&str>)> {
    let [verb, action, rest @ ..] = args else {
        return None;
    };
    if verb != "plan"
        || !matches!(
            action.as_str(),
            "test-push" | "pin-macs" | "cache-mover" | "fans-clean"
        )
    {
        return None;
    }
    match rest {
        [] => Some((action, None)),
        [option, value] if option == "--seconds" && action == "fans-clean" => {
            Some((action, Some(value)))
        }
        _ => None,
    }
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let Some((action, seconds)) = parse(args) else {
        return Err(Error::failed(hand_to_script(config, args).to_string()));
    };
    let requester = requester(|variable| std::env::var(variable).ok());
    let operation =
        ops::find("admin plan").ok_or_else(|| Error::failed("there is no operation admin plan"))?;
    let input = json!({"action": action, "seconds": seconds});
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
        std::error::Error::source(error).and_then(|cause| cause.downcast_ref::<AdminRefusal>());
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

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn only_the_plain_shapes_are_answered() {
        assert_eq!(parse(&words("plan test-push")), Some(("test-push", None)));
        assert_eq!(
            parse(&words("plan fans-clean --seconds 12")),
            Some(("fans-clean", Some("12")))
        );
        for odd in [
            "plan",
            "start test-push",
            "plan frobnicate",
            "plan test-push --seconds 3",
            "plan fans-clean --seconds",
            "plan fans-clean --evil 3",
            "plan fans-clean --seconds 3 4",
        ] {
            assert_eq!(parse(&words(odd)), None, "{odd}");
        }
    }
}

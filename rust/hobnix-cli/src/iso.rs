//! `hobnix iso --list|--dir` and `hobnix iso plan add|remove ...`: call the operations `iso list`, `iso dir` and `iso plan` and write their
//! `hs sys iso list|dir|plan` lines (`--list` and `--dir` of scripts/iso.sh and `plan` of scripts/iso-change.sh, which the rows keep as their
//! fallbacks). A plan that still needs the checksum ends with 2, as the script does. Only the plain shapes of a plan are answered here: an
//! action and a source, and options that each have their value; every other call, and every `start`, is handed to the script with the same
//! words, before anything is read or changed.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops::{self, IsoRefusal};
use hobnix_core::system::{Config, Host, SystemError, hand_off};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value, json};

const USAGE: &str = "usage: hobnix iso --list | --dir | plan add|remove <source> [options]";
const SCRIPT: &str = "iso-change.sh";
/// What `iso-change.sh plan` ends with when it still needs the checksum.
const EXIT_NEEDS: u8 = 2;

/// The words of a plan this module answers: the input of `iso plan`. A repeated option counts the last time, as in the script.
fn parse(args: &[String]) -> Option<Value> {
    let [verb, action, source, rest @ ..] = args else {
        return None;
    };
    if verb != "plan" || !matches!(action.as_str(), "add" | "remove") {
        return None;
    }
    let mut input = Map::new();
    input.insert("action".to_string(), json!(action));
    input.insert("source".to_string(), json!(source));
    let mut options = rest.iter().peekable();
    while let Some(option) = options.next() {
        match option.as_str() {
            "--no-checksum" => {
                input.insert("no_checksum".to_string(), json!(true));
            }
            "--name" | "--checksum" | "--confirm" => {
                let value = options.next()?;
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
    let read = |name: &str, input: &Value| -> Result<ops::Answer> {
        let operation = ops::find(name)
            .ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
        operation.call(&requester, input, &host)
    };
    let no_input = Value::Object(Map::new());
    match args {
        [word] if word == "--list" => print(&read("iso list", &no_input)?),
        [word] if word == "--dir" => print(&read("iso dir", &no_input)?),
        [verb, ..] if verb == "plan" || verb == "start" => match parse(args) {
            Some(input) => plan(read("iso plan", &input)),
            None => Err(Error::failed(hand_to_script(config, args).to_string())),
        },
        _ => Err(Error::refused(USAGE)),
    }
}

fn print(answer: &ops::Answer) -> Result<u8> {
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

/// The answer of a plan: its lines, 2 when it needs the checksum, or the lines of a refusal and 1.
fn plan(answer: Result<ops::Answer>) -> Result<u8> {
    match answer {
        Ok(lines) => {
            output::answer(lines.sys_lines())?;
            let needs = lines.sys_lines().starts_with("status\tneeds\n");
            Ok(if needs { EXIT_NEEDS } else { EXIT_OK })
        }
        Err(error @ Error::Refused(_)) => {
            output::answer(&refused_lines(&error))?;
            Ok(EXIT_REFUSED)
        }
        Err(error) => Err(error),
    }
}

/// The lines of `refuse_code`: `status`, `reason`, `code`.
fn refused_lines(error: &Error) -> String {
    let mut text = format!("status\trefused\nreason\t{}\n", error.message());
    let coded =
        std::error::Error::source(error).and_then(|cause| cause.downcast_ref::<IsoRefusal>());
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
                "plan add /a.iso --name x.iso --checksum aa --no-checksum --confirm y --name z.iso"
            )),
            Some(
                json!({"action": "add", "source": "/a.iso", "name": "z.iso", "checksum": "aa", "no_checksum": true, "confirm": "y"})
            )
        );
        assert_eq!(
            parse(&words("plan remove a.iso")),
            Some(json!({"action": "remove", "source": "a.iso"}))
        );
    }

    #[test]
    fn everything_else_is_the_scripts() {
        for odd in [
            "plan",
            "plan add",
            "start add /a.iso",
            "plan frobnicate a.iso",
            "plan add /a.iso --name",
            "plan add /a.iso --evil x",
            "plan add /a.iso x",
        ] {
            assert_eq!(parse(&words(odd)), None, "{odd}");
        }
    }
}

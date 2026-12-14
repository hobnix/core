//! `hobnix logs units|show [--unit <key>] [--level <level>] [--since <time>] [--lines <count>]`: calls the operations `logs units` and
//! `logs show` and writes their `hs sys logs` lines. The words and the refusals are those of scripts/logs.sh, which still answers
//! `logs follow`.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix logs units | show [--unit <key>] [--level err|warning|info] [--since 1h|today|boot] [--lines <N>]";

/// The options `logs show` takes, by the name of the field they fill.
const OPTIONS: [(&str, &str); 4] = [
    ("--unit", "unit"),
    ("--level", "level"),
    ("--since", "since"),
    ("--lines", "lines"),
];

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let (name, input) = match args.split_first() {
        // the script takes words after `units` and ignores them
        Some((word, _)) if word == "units" => ("logs units", Value::Object(Map::new())),
        Some((word, rest)) if word == "show" => ("logs show", show_input(rest)?),
        _ => return Err(Error::refused(USAGE)),
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let answer = operation.call(&requester, &input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

/// The fields of the words after `show`: an option with its value, the last of a repeated option counts, as in the script.
fn show_input(args: &[String]) -> Result<Value> {
    let mut fields = Map::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let Some((_, field)) = OPTIONS.iter().find(|(option, _)| option == word) else {
            return Err(Error::refused(format!("unknown option {word}")));
        };
        let value = words
            .next()
            .ok_or_else(|| Error::refused(format!("{word} needs a value")))?;
        fields.insert((*field).to_string(), Value::String(value.clone()));
    }
    Ok(Value::Object(fields))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &[&str]) -> Vec<String> {
        text.iter().map(|word| (*word).to_string()).collect()
    }

    #[test]
    fn options_fill_their_fields_and_the_last_of_a_repeat_counts() {
        let input = show_input(&words(&["--unit", "jobs", "--lines", "5", "--unit", "ssh"]))
            .expect("options");
        assert_eq!(input["unit"], "ssh");
        assert_eq!(input["lines"], "5");
    }

    #[test]
    fn an_unknown_option_or_a_missing_value_is_refused() {
        assert!(show_input(&words(&["--bogus"])).is_err());
        assert!(show_input(&words(&["--unit"])).is_err());
        assert!(show_input(&words(&["--unit=jobs"])).is_err());
    }
}

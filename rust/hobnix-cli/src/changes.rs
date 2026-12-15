//! `hobnix changes list [--since <YYYY-MM-DD> | --from <rev> | --all] [--list | --count]`: calls the operation `changes list` and writes its
//! `hs sys changes list` lines (`--list` of scripts/changes.sh, which the row keeps as its fallback). The words are those of the script, and
//! the last of `--list` and `--count` counts.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str =
    "usage: hobnix changes list [--since <YYYY-MM-DD> | --from <rev> | --all] [--list | --count]";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let Some((word, rest)) = args.split_first() else {
        return Err(Error::refused(USAGE));
    };
    if word != "list" {
        return Err(Error::refused(USAGE));
    }
    let input = input_of(rest)?;
    let operation = ops::find("changes list")
        .ok_or_else(|| Error::failed("there is no operation changes list"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let answer = operation.call(&requester, &input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

/// The fields of the words after `list`, as the script reads them: an option with its value, the last of a repeat counts.
fn input_of(args: &[String]) -> Result<Value> {
    let mut fields = Map::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--since" | "--from" => {
                let value = words.next().ok_or_else(|| Error::refused(USAGE))?;
                fields.insert(
                    word.trim_start_matches('-').to_string(),
                    Value::String(value.clone()),
                );
            }
            "--all" => {
                fields.insert("all".to_string(), Value::Bool(true));
            }
            "--list" => {
                fields.insert("count".to_string(), Value::Bool(false));
            }
            "--count" => {
                fields.insert("count".to_string(), Value::Bool(true));
            }
            _ => return Err(Error::refused(USAGE)),
        }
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
    fn the_options_fill_their_fields_and_the_last_of_list_and_count_counts() {
        let input = input_of(&words(&[
            "--since",
            "2026-01-01",
            "--all",
            "--count",
            "--list",
            "--count",
        ]))
        .expect("options");
        assert_eq!(input["since"], "2026-01-01");
        assert_eq!(input["all"], true);
        assert_eq!(input["count"], true);
        let listed = input_of(&words(&["--count", "--list"])).expect("options");
        assert_eq!(listed["count"], false);
        assert_eq!(input_of(&[]).expect("none"), serde_json::json!({}));
    }

    #[test]
    fn an_unknown_word_or_an_option_without_its_value_is_a_usage_error() {
        for bad in [
            &["--bogus"][..],
            &["--since"][..],
            &["--from"][..],
            &["list"][..],
        ] {
            assert!(input_of(&words(bad)).is_err(), "{bad:?}");
        }
    }
}

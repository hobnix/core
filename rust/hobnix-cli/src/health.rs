//! `hobnix health list-acks`: calls the operation `health acks` and writes its `hs sys health acks` lines (`list-acks` of scripts/health-ack.sh, which
//! the row keeps as its fallback). `hobnix health list` writes the lines of `health-check.sh --list`, tests/health-list-rust.sh compares them. `hobnix health problems` writes `key<TAB>text` for each problem of the checks that are ported, in the order of
//! scripts/health-check.sh; no row uses it yet, tests/health-checks-rust.sh compares it with `health-check.sh --list`. The other words of the health
//! commands are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix health list-acks|problems|list";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    match args {
        [word] if word == "list-acks" => read("health acks", config),
        [word] if word == "problems" => problems(config),
        [word] if word == "list" => list(config),
        _ => Err(Error::refused(USAGE)),
    }
}

/// Calls the read operation `name`, which takes no input, and writes its lines.
fn read(name: &str, config: &Config) -> Result<u8> {
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

/// The lines of `health-check.sh --list`: key, text, acked or `-`, since, channels told, until and who. Nothing is written yet (the script
/// writes the file of the times at each run).
fn list(config: &Config) -> Result<u8> {
    let lines = hobnix_core::health::list_lines(&Host::from_config(config))?;
    output::answer(&lines)?;
    Ok(EXIT_OK)
}

/// `key<TAB>text` for each problem.
fn problems(config: &Config) -> Result<u8> {
    let found = hobnix_core::health::problems(&Host::from_config(config))?;
    let mut lines = String::new();
    for problem in found {
        for word in [problem.key.as_str(), "\t", problem.text.as_str(), "\n"] {
            lines.push_str(word);
        }
    }
    output::answer(&lines)?;
    Ok(EXIT_OK)
}

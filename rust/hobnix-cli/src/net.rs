//! `hobnix net-nics --list`, `net-check --list`, `netmap-counters`, `dns raw` and `ports --list`: the network reads of `hs sys` (the scripts
//! of those names stay as the fallbacks of the rows).

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value};

pub(crate) fn run(word: &str, args: &[String], config: &Config) -> Result<u8> {
    let listed = args.len() == 1 && args.first().is_some_and(|flag| flag == "--list");
    let name = match word {
        "net-nics" if listed => "net nics",
        "net-check" if listed => "net check",
        "netmap-counters" if args.is_empty() => "netmap counters",
        "dns" if args.len() == 1 && args.first().is_some_and(|given| given == "raw") => "dns list",
        "ports" if listed => "ports list",
        _ => {
            return Err(Error::refused(format!(
                "usage: hobnix {word}{}",
                usage_of(word)
            )));
        }
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    // `net check` and `ports list` print their rows and still say that one of them is bad
    let bad = match name {
        "net check" => Some((1, "fail")),
        "ports list" => Some((6, "WARN")),
        _ => None,
    };
    let failed = bad.is_some_and(|(column, marker)| {
        answer
            .sys_lines()
            .lines()
            .any(|line| line.split('\t').nth(column) == Some(marker))
    });
    Ok(if failed { EXIT_REFUSED } else { EXIT_OK })
}

fn usage_of(word: &str) -> &'static str {
    match word {
        "netmap-counters" => "",
        "dns" => " raw",
        _ => " --list",
    }
}

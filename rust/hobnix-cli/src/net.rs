//! `hobnix net-nics --list`, `net-check --list` and `netmap-counters`: the network reads of `hs sys` (`net-nics.sh`, `net-check.sh` and
//! `netmap-counters.sh`, which the rows keep as their fallbacks).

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
    // `net check` prints its rows and still says that one of them failed
    let failed = name == "net check"
        && answer
            .sys_lines()
            .lines()
            .any(|line| line.split('\t').nth(1) == Some("fail"));
    Ok(if failed { EXIT_REFUSED } else { EXIT_OK })
}

fn usage_of(word: &str) -> &'static str {
    if word == "netmap-counters" {
        ""
    } else {
        " --list"
    }
}

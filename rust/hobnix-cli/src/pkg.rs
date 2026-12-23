//! `hobnix pkg --list|--repos`: calls the operation `pkg list` or `pkg repos` and writes its `hs sys pkg list|repos` lines (the same flags of
//! scripts/pkg.sh, which the rows keep as their fallback). The other words of `pkg.sh` are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix pkg --list|--repos|--available|--market|--updates [--waits]";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    // the script ignores what follows the flag, except `--waits` of `--updates`
    let (name, input) = match args.first().map(String::as_str) {
        Some("--list") => ("pkg list", Value::Object(Map::new())),
        Some("--repos") => ("pkg repos", Value::Object(Map::new())),
        Some("--available") => ("pkg available", Value::Object(Map::new())),
        Some("--market") => ("pkg market", Value::Object(Map::new())),
        Some("--updates") => {
            let mut input = Map::new();
            if args.iter().skip(1).any(|word| word == "--waits") {
                input.insert("waits".to_string(), Value::Bool(true));
            }
            ("pkg updates", Value::Object(input))
        }
        _ => return Err(Error::refused(USAGE)),
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let answer = operation.call(&requester, &input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

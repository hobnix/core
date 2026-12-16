//! `hobnix parts --list|--pending`: calls the operation `parts list` or `parts pending` and writes its `hs sys parts list|pending` lines (the
//! same flags of scripts/parts.sh, which the rows keep as their fallback). Words after the flag are ignored, as the script ignores them.

mod change;

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix parts --list|--pending|plan|start enable|disable <part>";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let name = match args.first().map(String::as_str) {
        Some("plan" | "start") => return change::run(args, config),
        Some("--list") => "parts list",
        Some("--pending") => "parts pending",
        _ => return Err(Error::refused(USAGE)),
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

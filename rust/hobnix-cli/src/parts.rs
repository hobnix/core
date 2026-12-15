//! `hobnix parts --pending`: calls the operation `parts pending` and writes its `hs sys parts pending` lines (`--pending` of scripts/parts.sh,
//! which the row keeps as its fallback). Words after `--pending` are ignored, as the script ignores them.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix parts --pending";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args.first().map(String::as_str) != Some("--pending") {
        return Err(Error::refused(USAGE));
    }
    let operation = ops::find("parts pending")
        .ok_or_else(|| Error::failed("there is no operation parts pending"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

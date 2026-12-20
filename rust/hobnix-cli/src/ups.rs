//! `hobnix ups status`: calls the operation `ups status` and writes its `hs sys ups status` lines (`status` of scripts/ups.sh, which the row keeps
//! as its fallback). `show`, `power`, `event` and `deadline` are not ported.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix ups status";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args.first().map(String::as_str) != Some("status") {
        return Err(Error::refused(USAGE));
    }
    let operation =
        ops::find("ups status").ok_or_else(|| Error::failed("there is no operation ups status"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

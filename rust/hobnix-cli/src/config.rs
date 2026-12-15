//! `hobnix config list`: calls the operation `config list` and writes its `hs sys config list` lines (`list` of scripts/config-read.sh, which the
//! row keeps as its fallback). `config check` is not ported: it stays in that script. Words after `list` are ignored, as the script ignores them.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix config list";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args.first().map(String::as_str) != Some("list") {
        return Err(Error::refused(USAGE));
    }
    let operation = ops::find("config list")
        .ok_or_else(|| Error::failed("there is no operation config list"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

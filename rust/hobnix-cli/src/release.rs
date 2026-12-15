//! `hobnix release show`: calls the operation `release show` and writes its `hs sys release show` lines (`--show` of scripts/release-channel.sh,
//! which the row keeps as its fallback). `release plan` and `release start` are not ported. Words after `show` are ignored, as the script
//! ignores them.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix release show";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args.first().map(String::as_str) != Some("show") {
        return Err(Error::refused(USAGE));
    }
    let operation = ops::find("release show")
        .ok_or_else(|| Error::failed("there is no operation release show"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

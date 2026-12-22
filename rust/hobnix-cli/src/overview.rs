//! `hobnix overview`: calls the operation `overview` and writes its `hs sys status` lines (scripts/overview-status.sh, which the row keeps as its
//! fallback). The script reads no argument and ignores the ones it gets; so does this.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

pub(crate) fn run(_args: &[String], config: &Config) -> Result<u8> {
    let operation =
        ops::find("overview").ok_or_else(|| Error::failed("there is no operation overview"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

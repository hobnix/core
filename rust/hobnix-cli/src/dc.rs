//! `hobnix dc state`: calls the operation `dc state` and writes its `hs sys dc state` lines.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix dc state";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args != ["state"] {
        return Err(Error::refused(USAGE));
    }
    let requester = requester(|variable| std::env::var(variable).ok());
    let operation =
        ops::find("dc state").ok_or_else(|| Error::failed("there is no operation dc state"))?;
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

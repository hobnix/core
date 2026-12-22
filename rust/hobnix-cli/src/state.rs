//! `hobnix state problems`: calls the operation `state problems` and writes its `hs sys state problems` lines (`problems` of scripts/state.sh,
//! which the row keeps as its fallback). The other words of `state.sh` are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix state problems";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    match args {
        [word] if word == "problems" => {
            let operation = ops::find("state problems")
                .ok_or_else(|| Error::failed("there is no operation state problems"))?;
            let requester = requester(|variable| std::env::var(variable).ok());
            let no_input = Value::Object(Map::new());
            let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
            output::answer(answer.sys_lines())?;
            Ok(EXIT_OK)
        }
        _ => Err(Error::refused(USAGE)),
    }
}

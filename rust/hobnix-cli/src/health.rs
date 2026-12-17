//! `hobnix health list-acks`: calls the operation `health acks` and writes its `hs sys health acks` lines (`list-acks` of scripts/health-ack.sh, which
//! the row keeps as its fallback). The other words of the health commands are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix health list-acks";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    match args {
        [word] if word == "list-acks" => read("health acks", config),
        _ => Err(Error::refused(USAGE)),
    }
}

/// Calls the read operation `name`, which takes no input, and writes its lines.
fn read(name: &str, config: &Config) -> Result<u8> {
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

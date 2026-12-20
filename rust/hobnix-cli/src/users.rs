//! `hobnix users --list|--groups`: calls the operations `users list` and `users groups` and writes their `hs sys users list|groups` lines.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix users --list | hobnix users --groups";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let name = match args {
        [word] if word == "--list" => "users list",
        [word] if word == "--groups" => "users groups",
        _ => return Err(Error::refused(USAGE)),
    };
    let requester = requester(|variable| std::env::var(variable).ok());
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

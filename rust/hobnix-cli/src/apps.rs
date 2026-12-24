//! `hobnix apps --health`: calls the operation `apps health` and writes its `hs sys apps health` lines
//! (the same lines as scripts/apps-list.sh --health, which the row keeps as its fallback).

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix apps --health";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let name = match args {
        [word] if word == "--health" => "apps health",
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

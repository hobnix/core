//! `hobnix notify --providers`: calls the operation `notify providers` and writes its `hs sys notify providers` lines (`--providers` of
//! scripts/notify-channel.sh, which the row keeps as its fallback). The other words of the channel script are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix notify --providers";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    match args.first().map(String::as_str) {
        Some("--providers") => read("notify providers", config),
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

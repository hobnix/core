//! `hobnix iso --list|--dir`: calls the operation `iso list` or `iso dir` and writes its `hs sys iso list|dir` lines (`--list` and `--dir` of
//! scripts/iso.sh, which the rows keep as their fallback). Adding and removing an image are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix iso --list | --dir";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let name = match args {
        [word] if word == "--list" => "iso list",
        [word] if word == "--dir" => "iso dir",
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

//! `hobnix recipes --list|--versions`: calls the operation `recipes list` or `recipes versions` and writes its `hs sys recipes list|versions`
//! lines (the same lines as scripts/recipes-list.sh and scripts/recipes-versions.sh, which the rows keep as their fallback).

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix recipes --list|--versions";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let name = match args {
        [word] if word == "--list" => "recipes list",
        [word] if word == "--versions" => "recipes versions",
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

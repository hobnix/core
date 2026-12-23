//! `hobnix recipes --list`: calls the operation `recipes list` and writes its `hs sys recipes list` lines (the same lines as
//! scripts/recipes-list.sh, which the row keeps as its fallback).

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix recipes --list";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args != ["--list"] {
        return Err(Error::refused(USAGE));
    }
    let operation = ops::find("recipes list")
        .ok_or_else(|| Error::failed("there is no operation recipes list"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

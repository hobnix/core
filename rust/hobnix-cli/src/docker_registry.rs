//! `hobnix docker-registry --list`: calls the operation `docker registries` and writes its `hs sys docker registries` lines (`--list` of
//! scripts/docker-registry-change.sh, which the row keeps as its fallback). Adding and removing a login are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix docker-registry --list";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if !matches!(args, [word] if word == "--list") {
        return Err(Error::refused(USAGE));
    }
    let operation = ops::find("docker registries")
        .ok_or_else(|| Error::failed("there is no operation docker registries"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

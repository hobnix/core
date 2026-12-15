//! `hobnix ssh-key --list`: calls the operation `ssh-key list` and writes its `hs sys ssh-key list` lines.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix ssh-key --list";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args != ["--list"] {
        return Err(Error::refused(USAGE));
    }
    let requester = requester(|name| std::env::var(name).ok());
    let operation = ops::find("ssh-key list")
        .ok_or_else(|| Error::failed("there is no operation ssh-key list"))?;
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

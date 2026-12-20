//! `hobnix ssh-key --list`: calls the operation `ssh-key list` and writes its `hs sys ssh-key list` lines.
//! `hobnix ssh-key plan|start <add|remove> ...`: the changes `ssh-key add` and `ssh-key remove` (change.rs).

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

mod change;

const USAGE: &str = "usage: hobnix ssh-key --list | hobnix ssh-key plan|start add <public key line> | remove <id> [--confirm remove]";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if matches!(args.first().map(String::as_str), Some("plan" | "start")) {
        return change::run(args, config);
    }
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

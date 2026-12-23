//! `hobnix pkg --list`: calls the operation `pkg list` and writes its `hs sys pkg list` lines (`--list` of scripts/pkg.sh, which the row
//! keeps as its fallback). The other words of `pkg.sh` are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix pkg --list";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    // the script ignores what follows `--list`
    match args.first().map(String::as_str) {
        Some("--list") => {
            let operation = ops::find("pkg list")
                .ok_or_else(|| Error::failed("there is no operation pkg list"))?;
            let requester = requester(|variable| std::env::var(variable).ok());
            let no_input = Value::Object(Map::new());
            let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
            output::answer(answer.sys_lines())?;
            Ok(EXIT_OK)
        }
        _ => Err(Error::refused(USAGE)),
    }
}

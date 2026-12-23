//! `hobnix pkg --list|--repos`: calls the operation `pkg list` or `pkg repos` and writes its `hs sys pkg list|repos` lines (the same flags of
//! scripts/pkg.sh, which the rows keep as their fallback). The other words of `pkg.sh` are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix pkg --list|--repos|--available";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    // the script ignores what follows the flag
    let name = match args.first().map(String::as_str) {
        Some("--list") => "pkg list",
        Some("--repos") => "pkg repos",
        Some("--available") => "pkg available",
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

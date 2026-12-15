//! `hobnix system updates`: calls the operation `system updates` and writes its `hs sys system updates` lines (scripts/system-updates.sh, which
//! the row keeps as its fallback). The other `hs sys system` rows are not ported. Words after `updates` are ignored, as the script ignores them.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix system updates";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if args.first().map(String::as_str) != Some("updates") {
        return Err(Error::refused(USAGE));
    }
    let operation = ops::find("system updates")
        .ok_or_else(|| Error::failed("there is no operation system updates"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

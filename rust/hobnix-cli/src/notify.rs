//! `hobnix notify --providers|--list|--show <name>`: calls the operations `notify providers`, `notify channels` and `notify channel` and writes their
//! `hs sys notify` lines (the same words of scripts/notify-channel.sh, which the rows keep as their fallback). The words that change a channel
//! are not ported yet.

mod plan;
mod send;
mod start;

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value, json};

const USAGE: &str = "usage: hobnix notify --providers|--list|--show <name>|plan|start <action> ...";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if matches!(words.first(), Some(&"plan" | &"start")) {
        return plan::run(args, config);
    }
    if words.first() == Some(&"send") {
        return send::run(args.get(1..).unwrap_or_default(), config);
    }
    match words.as_slice() {
        ["--providers", ..] => read("notify providers", &Value::Object(Map::new()), config),
        ["--list", ..] => read("notify channels", &Value::Object(Map::new()), config),
        ["--show", name, ..] => read("notify channel", &json!({ "name": name }), config),
        _ => Err(Error::refused(USAGE)),
    }
}

/// Calls the read operation `name` and writes its lines.
fn read(name: &str, input: &Value, config: &Config) -> Result<u8> {
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let answer = operation.call(&requester, input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

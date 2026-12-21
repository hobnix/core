//! `hobnix users --list|--groups|--details user|group <name>`: calls the operations `users list`, `users groups`, `users details` and
//! `users group-details` and writes their `hs sys users ...` lines.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value, json};

const USAGE: &str = "usage: hobnix users --list | --groups | --details user|group <name> | plan|start <name> <action> ...";

mod change;
mod password;

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if matches!(args.first().map(String::as_str), Some("plan" | "start")) {
        return change::run(args, config);
    }
    let (name, input) = match args {
        [word] if word == "--list" => ("users list", Value::Object(Map::new())),
        [word] if word == "--groups" => ("users groups", Value::Object(Map::new())),
        [word, kind, who] if word == "--details" && kind == "user" => {
            ("users details", json!({"name": who}))
        }
        [word, kind, who] if word == "--details" && kind == "group" => {
            ("users group-details", json!({"name": who}))
        }
        _ => return Err(Error::refused(USAGE)),
    };
    let requester = requester(|variable| std::env::var(variable).ok());
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let answer = operation.call(&requester, &input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

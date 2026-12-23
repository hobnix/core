//! `hobnix docker --list|--containers|--apps|--health|--status|--logs <app> [lines]`: calls the operation `docker list`, `docker containers` or `docker status` and writes its
//! `hs sys docker list|containers|status` lines (`--list`, `--containers` and `--status` of scripts/docker.sh, which the rows keep as their fallback). The other words of `hs docker` are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix docker --list | --containers | --apps | --health | --status | --logs <app> [lines]";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let (name, input) = match args {
        [word] if word == "--list" => ("docker list", Value::Object(Map::new())),
        [word] if word == "--containers" => ("docker containers", Value::Object(Map::new())),
        [word] if word == "--health" => ("docker health", Value::Object(Map::new())),
        [word] if word == "--apps" => ("docker apps", Value::Object(Map::new())),
        [word] if word == "--status" => ("docker status", Value::Object(Map::new())),
        // `--logs <app> [lines]`: words after those are not read, as docker.sh does
        [word, app, rest @ ..] if word == "--logs" => {
            let mut input = Map::new();
            input.insert("app".to_string(), Value::String(app.clone()));
            if let Some(lines) = rest.first() {
                input.insert("lines".to_string(), Value::String(lines.clone()));
            }
            ("docker logs", Value::Object(input))
        }
        _ => return Err(Error::refused(USAGE)),
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let answer = operation.call(&requester, &input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

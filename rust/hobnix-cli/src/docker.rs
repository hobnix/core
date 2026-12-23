//! `hobnix docker --list|--containers|--status`: calls the operation `docker list`, `docker containers` or `docker status` and writes its
//! `hs sys docker list|containers|status` lines (`--list`, `--containers` and `--status` of scripts/docker.sh, which the rows keep as their fallback). The other words of `hs docker` are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str = "usage: hobnix docker --list | --containers | --status";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let name = match args {
        [word] if word == "--list" => "docker list",
        [word] if word == "--containers" => "docker containers",
        [word] if word == "--status" => "docker status",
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

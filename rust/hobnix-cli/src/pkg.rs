//! `hobnix pkg --list|--repos|--available|--market|--cards|--fit|--integrations [<name>]|--history <name> [--repo R]|--show <name> [--repo R]|--asset <name> <file> [--repo R]|--capabilities|--states|--state|--updates`: calls the operation of the same name and writes its `hs sys pkg ...` lines
//! (the same flags of scripts/pkg.sh, which the rows keep as their fallback). `hobnix pkg plan|start install|update|remove|fetch|repo-add|repo-remove` is
//! in install.rs, `secret-set` in secret.rs and `bundle` in bundle.rs. The other words of `pkg.sh` are not ported yet.

use crate::ct::requester;
use crate::output;
use hobnix_core::ops;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value};

mod bundle;
mod install;
mod secret;

const USAGE: &str = "usage: hobnix pkg --list|--repos|--available|--market|--cards|--fit|--integrations [<name>]|--history <name> [--repo R]|--show <name> [--repo R]|--asset <name> <file> [--repo R]|--capabilities|--states|--state|\
     --updates [--waits]|plan|start install <name> [--repo R]|plan|start update <name> [--yes|--confirm <name>]|plan|start fetch [<repo>]|plan|start remove <name>|plan|start secret-set <package> <secret>|plan|start bundle <name>[,<name>...]|plan|start repo-add <name> <url>|repo-remove <name>";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    match args.first().map(String::as_str) {
        Some("plan" | "start") if args.get(1).is_some_and(|word| word == "secret-set") => {
            secret::run(args, config)
        }
        Some("plan" | "start") if args.get(1).is_some_and(|word| word == "bundle") => {
            bundle::run(args, config)
        }
        Some("plan" | "start") => install::run(args, config),
        _ => read(args, config),
    }
}

/// The reads, one flag each.
fn read(args: &[String], config: &Config) -> Result<u8> {
    // the script ignores what follows the flag, except `--waits` of `--updates`
    let (name, input) = match args.first().map(String::as_str) {
        Some("--list") => ("pkg list", Value::Object(Map::new())),
        Some("--repos") => ("pkg repos", Value::Object(Map::new())),
        Some("--available") => ("pkg available", Value::Object(Map::new())),
        Some("--market") => ("pkg market", Value::Object(Map::new())),
        // `--history <name> [--repo R]`: the name is the word after the flag, the repository the word after the first `--repo`
        Some("--history") => {
            let rest = args.get(1..).unwrap_or_default();
            let name = rest.first().ok_or_else(|| Error::refused(USAGE))?;
            let mut input = Map::new();
            input.insert("name".to_string(), Value::String(name.clone()));
            let mut words = rest.iter();
            if words.any(|word| word == "--repo") {
                let repo = words.next().ok_or_else(|| Error::refused(USAGE))?;
                input.insert("repo".to_string(), Value::String(repo.clone()));
            }
            ("pkg history", Value::Object(input))
        }
        // `--show <name> [--repo R]`
        Some("--show") => return show(args.get(1..).unwrap_or_default(), config),
        // `--asset <name> <file> [--repo R]`
        Some("--asset") => {
            let rest = args.get(1..).unwrap_or_default();
            let (Some(name), Some(file)) = (rest.first(), rest.get(1)) else {
                return Err(Error::refused(USAGE));
            };
            let mut input = Map::new();
            input.insert("name".to_string(), Value::String(name.clone()));
            input.insert("file".to_string(), Value::String(file.clone()));
            let mut words = rest.iter();
            if words.any(|word| word == "--repo") {
                let repo = words.next().ok_or_else(|| Error::refused(USAGE))?;
                input.insert("repo".to_string(), Value::String(repo.clone()));
            }
            ("pkg asset", Value::Object(input))
        }
        // `--integrations [<name>]`
        Some("--integrations") => {
            let mut input = Map::new();
            if let Some(name) = args.get(1) {
                input.insert("name".to_string(), Value::String(name.clone()));
            }
            ("pkg integrations", Value::Object(input))
        }
        // the flag of pkg-fit.sh, which takes none
        Some("--fit") => ("pkg fit", Value::Object(Map::new())),
        Some("--cards") => ("pkg cards", Value::Object(Map::new())),
        Some("--capabilities") => ("pkg capabilities", Value::Object(Map::new())),
        // `--state` of pkg-refresh.sh
        Some("--state") => ("pkg index", Value::Object(Map::new())),
        // `--kind` and `--health` of the script are not here: only the row of `hs sys pkg states` uses this word
        Some("--states") if args.len() == 1 => ("pkg states", Value::Object(Map::new())),
        Some("--updates") => {
            let mut input = Map::new();
            if args.iter().skip(1).any(|word| word == "--waits") {
                input.insert("waits".to_string(), Value::Bool(true));
            }
            ("pkg updates", Value::Object(input))
        }
        _ => return Err(Error::refused(USAGE)),
    };
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let answer = operation.call(&requester, &input, &Host::from_config(config))?;
    output::answer_bytes(answer.bytes())?;
    Ok(EXIT_OK)
}

/// `--show`: a refusal is an answer of the row (`status refused` and the reason on one line), with exit code 1.
fn show(rest: &[String], config: &Config) -> Result<u8> {
    let name = rest.first().ok_or_else(|| Error::refused(USAGE))?;
    let mut input = Map::new();
    input.insert("name".to_string(), Value::String(name.clone()));
    let mut words = rest.iter();
    if words.any(|word| word == "--repo") {
        let repo = words.next().ok_or_else(|| Error::refused(USAGE))?;
        input.insert("repo".to_string(), Value::String(repo.clone()));
    }
    let operation =
        ops::find("pkg show").ok_or_else(|| Error::failed("there is no operation pkg show"))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    match operation.call(
        &requester,
        &Value::Object(input),
        &Host::from_config(config),
    ) {
        Ok(answer) => {
            output::answer_bytes(answer.bytes())?;
            Ok(EXIT_OK)
        }
        Err(error @ Error::Refused(_)) => {
            let reason: Vec<&str> = error.message().split_whitespace().collect();
            output::answer(&format!("status\trefused\nreason\t{}\n", reason.join(" ")))?;
            Ok(EXIT_REFUSED)
        }
        Err(error) => Err(error),
    }
}

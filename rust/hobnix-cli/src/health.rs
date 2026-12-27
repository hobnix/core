//! `hobnix health list-acks`: calls the operation `health acks` and writes its `hs sys health acks` lines (`list-acks` of scripts/health-ack.sh, which
//! the row keeps as its fallback). `hobnix health --list` writes the lines of `health-check.sh --list` and leaves its record (the times, the events,
//! the channels told), `--info` those of `health-check.sh --info`: the rows `hs sys health list` and `hs sys health info`, which keep the script as
//! their fallback. `list` is the same as `--list`. `hobnix health problems` writes `key<TAB>text` for each problem, in the order of the script; no row
//! uses it, tests/health-checks-rust.sh compares it with `health-check.sh --list`. `next` writes the lines of `health.sh next` (the row `hs sys health next`, which keeps the script as its fallback). `--dry-run` writes what `health-check.sh --dry-run` says (the row `hs sys health dry-run`, which keeps the script as its fallback). `report` is the end of a real run of the script (see report.rs).

mod change;
mod report;

use crate::ct::requester;
use crate::output;
use hobnix_core::ops::{self, SendWords, notify_dry_run};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Map, Value};

const USAGE: &str =
    "usage: hobnix health list-acks|problems|list|--list|--info|next|--dry-run|plan|start|report";

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    if matches!(args.first().map(String::as_str), Some("plan" | "start")) {
        return change::run(args, config);
    }
    if args.first().is_some_and(|word| word == "report") {
        return report::run(args.get(1..).unwrap_or_default(), config);
    }
    match args {
        [word] if word == "list-acks" => read("health acks", config),
        [word] if word == "problems" => problems(config),
        [word] if word == "list" || word == "--list" => list(config),
        [word] if word == "--info" => info(config),
        [word] if word == "next" => next(config),
        [word] if word == "--dry-run" => dry_run(config),
        _ => Err(Error::refused(USAGE)),
    }
}

/// Calls the read operation `name`, which takes no input, and writes its lines.
fn read(name: &str, config: &Config) -> Result<u8> {
    let operation =
        ops::find(name).ok_or_else(|| Error::failed(format!("there is no operation {name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let no_input = Value::Object(Map::new());
    let answer = operation.call(&requester, &no_input, &Host::from_config(config))?;
    output::answer(answer.sys_lines())?;
    Ok(EXIT_OK)
}

/// The lines of `health-check.sh --list`: key, text, acked or `-`, since, channels told, until and who. Nothing is written yet (the script
/// writes the file of the times at each run).
fn list(config: &Config) -> Result<u8> {
    let lines = hobnix_core::health::list_lines(&Host::from_config(config))?;
    output::answer(&lines)?;
    Ok(EXIT_OK)
}

/// The lines of `health-check.sh --info`: package, check id, title and message of the info rows of the package health checks.
fn info(config: &Config) -> Result<u8> {
    let lines = hobnix_core::health::info_lines(&Host::from_config(config))?;
    output::answer(&lines)?;
    Ok(EXIT_OK)
}

/// The lines of `health.sh next`: each problem that is not acknowledged, a tab, the command that helps.
fn next(config: &Config) -> Result<u8> {
    let lines = hobnix_core::health::next_lines(&Host::from_config(config))?;
    output::answer(&lines)?;
    Ok(EXIT_OK)
}

/// What `health-check.sh --dry-run` prints: the open problems, the acknowledged ones and what the message would look like. Nothing is sent.
fn dry_run(config: &Config) -> Result<u8> {
    let host = Host::from_config(config);
    let report = hobnix_core::health::dry_run(&host)?;
    output::answer(&report.lines)?;
    if let Some([title, message, priority, category]) = report.message {
        let words = SendWords {
            category,
            args: vec![title, message, priority],
            ..SendWords::default()
        };
        if let Some(lines) = notify_dry_run(&host, &words)? {
            output::answer(&lines)?;
        }
    }
    Ok(EXIT_OK)
}

/// `key<TAB>text` for each problem.
fn problems(config: &Config) -> Result<u8> {
    let found = hobnix_core::health::problems(&Host::from_config(config))?;
    let mut lines = String::new();
    for problem in found {
        for word in [problem.key.as_str(), "\t", problem.text.as_str(), "\n"] {
            lines.push_str(word);
        }
    }
    output::answer(&lines)?;
    Ok(EXIT_OK)
}

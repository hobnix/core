//! `hobnix pkg plan|start install <name> [--repo R]`: the operation `pkg install`. `plan` says what would be installed, `start` runs
//! it as a core job. The rows of `hs sys pkg plan|start` stay with scripts/pkg-change.sh.

use crate::ct::power::asker;
use crate::ct::requester;
use crate::{jobs, output};
use hobnix_core::jobs::RequestId;
use hobnix_core::ops::{self, InstallRefusal};
use hobnix_core::runner::{KernelLocker, Origin, Started, StoreBook};
use hobnix_core::system::{Config, Host, UnitName};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value};
use std::error::Error as _;

const USAGE: &str = "usage: hobnix pkg plan|start install <name> [--repo <repository>]";

/// What the words ask for.
#[derive(Debug, PartialEq, Eq)]
struct Request<'a> {
    is_start: bool,
    name: &'a str,
    repository: Option<&'a str>,
}

/// `args` = everything after `pkg`.
fn parse(args: &[String]) -> Result<Request<'_>> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (verb, name, repository) = match words.as_slice() {
        [verb, "install", name] => (*verb, *name, None),
        [verb, "install", name, "--repo", repository] => (*verb, *name, Some(*repository)),
        _ => return Err(Error::refused(USAGE)),
    };
    Ok(Request {
        is_start: verb == "start",
        name,
        repository,
    })
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let request = parse(args)?;
    let (lines, code) = match answer(&request, config) {
        Ok(lines) => (lines, EXIT_OK),
        Err(error) => (refused_lines(&error), EXIT_REFUSED),
    };
    output::answer(&lines)?;
    Ok(code)
}

fn answer(request: &Request<'_>, config: &Config) -> Result<String> {
    let operation = ops::find("pkg install")
        .ok_or_else(|| Error::failed("there is no operation pkg install"))?;
    let mut input = Map::new();
    input.insert("name".to_string(), Value::String(request.name.to_string()));
    if let Some(repository) = request.repository {
        input.insert("repo".to_string(), Value::String(repository.to_string()));
    }
    let input = Value::Object(input);
    let requester = requester(|name| std::env::var(name).ok());
    let host = Host::from_config(config);
    if !request.is_start {
        let plan = operation.plan(&requester, &input, &host)?;
        let mut lines = vec!["status\tok".to_string()];
        lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
        lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
        lines.push(format!("command\ths pkg install {}", request.name));
        lines.push("long\tyes".to_string());
        return Ok(lines.into_iter().map(|line| line + "\n").collect());
    }
    let from = asker(|name| std::env::var(name).ok());
    let origin = Origin {
        request: RequestId::from_env()?,
        source: from.source,
        initiator: &from.initiator,
    };
    let store = jobs::open_store()?;
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host: &host,
    };
    let desk = StoreBook {
        store: &store,
        host: &host,
    };
    let job = match operation.start(&requester, &input, origin, &host, &desk, &locker)? {
        Started::New { job, .. } | Started::Existing { job } => job,
    };
    let unit = UnitName::for_job(&job)?;
    Ok(format!("status\tstarted\nunit\t{}\n", unit.as_str()))
}

/// `status refused`, one `reason` line per line of the text, and the code when the refusal has one.
fn refused_lines(error: &Error) -> String {
    let mut lines = vec!["status\trefused".to_string()];
    let reasons = error
        .message()
        .lines()
        .filter(|line| !line.trim().is_empty());
    lines.extend(reasons.map(|line| format!("reason\t{}", line.trim())));
    let code = error
        .source()
        .and_then(|cause| cause.downcast_ref::<InstallRefusal>())
        .and_then(InstallRefusal::code);
    lines.extend(code.map(|code| format!("code\t{code}")));
    lines.into_iter().map(|line| line + "\n").collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &[&str]) -> Vec<String> {
        text.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_name_and_the_repository_are_read() {
        let given = words(&["start", "install", "files", "--repo", "mine"]);
        assert_eq!(
            parse(&given).expect("words"),
            Request {
                is_start: true,
                name: "files",
                repository: Some("mine"),
            }
        );
        assert!(parse(&words(&["plan", "install"])).is_err());
    }
}

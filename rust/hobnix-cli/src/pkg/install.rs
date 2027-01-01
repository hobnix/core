//! `hobnix pkg plan|start install <name> [--repo R]`, `pkg plan|start update <name> [--yes | --confirm <name>]` and
//! `pkg plan|start fetch [<repository>]`: the operations `pkg install`, `pkg update` and `pkg fetch`. `plan` says what would happen, `start` runs it as a core job; an update starts only with `--yes`
//! or, when it asks for new permissions, with the typed name. The rows of `hs sys pkg plan|start` stay with scripts/pkg-change.sh.

use crate::ct::power::asker;
use crate::ct::requester;
use crate::{jobs, output};
use hobnix_core::jobs::RequestId;
use hobnix_core::ops::{self, InstallRefusal, Plan};
use hobnix_core::runner::{KernelLocker, Origin, Started, StoreBook};
use hobnix_core::system::{Config, Host, UnitName};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Map, Value};
use std::error::Error as _;

const USAGE: &str = "usage: hobnix pkg plan|start install <name> [--repo <repository>]\n\
                     hobnix pkg plan|start update <name> [--yes | --confirm <name>]\n\
                     hobnix pkg plan|start fetch [<repository>]";

/// What the words ask for.
#[derive(Debug, PartialEq, Eq)]
struct Request<'a> {
    is_start: bool,
    action: Action<'a>,
    /// The package; empty for a fetch.
    name: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
enum Action<'a> {
    Install {
        repository: Option<&'a str>,
    },
    Update {
        is_yes: bool,
        confirm: Option<&'a str>,
    },
    Fetch {
        repository: Option<&'a str>,
    },
}

/// `args` = everything after `pkg`.
fn parse(args: &[String]) -> Result<Request<'_>> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (verb, name, action) = match words.as_slice() {
        [verb, "fetch"] => (*verb, "", Action::Fetch { repository: None }),
        [verb, "fetch", repository] => {
            let repository = Some(*repository);
            (*verb, "", Action::Fetch { repository })
        }
        [verb, "install", name] => (*verb, *name, Action::Install { repository: None }),
        [verb, "install", name, "--repo", repository] => {
            let repository = Some(*repository);
            (*verb, *name, Action::Install { repository })
        }
        [verb, "update", name, rest @ ..] => {
            let (is_yes, confirm) = match rest {
                [] => (false, None),
                ["--yes"] => (true, None),
                ["--confirm", typed] => (false, Some(*typed)),
                _ => return Err(Error::refused(USAGE)),
            };
            (*verb, *name, Action::Update { is_yes, confirm })
        }
        _ => return Err(Error::refused(USAGE)),
    };
    Ok(Request {
        is_start: verb == "start",
        action,
        name,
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
    let called = match request.action {
        Action::Install { .. } => "pkg install",
        Action::Update { .. } => "pkg update",
        Action::Fetch { .. } => "pkg fetch",
    };
    let operation = ops::find(called)
        .ok_or_else(|| Error::failed(format!("there is no operation {called}")))?;
    let mut input = Map::new();
    let mut put = |key: &str, value: &str| {
        input.insert(key.to_string(), Value::String(value.to_string()));
    };
    if !request.name.is_empty() {
        put("name", request.name);
    }
    match request.action {
        Action::Install {
            repository: Some(repository),
        }
        | Action::Fetch {
            repository: Some(repository),
        } => put("repo", repository),
        Action::Update {
            confirm: Some(typed),
            ..
        } => put("confirm", typed),
        Action::Install { .. } | Action::Update { .. } | Action::Fetch { .. } => {}
    }
    let input = Value::Object(input);
    let requester = requester(|name| std::env::var(name).ok());
    let host = Host::from_config(config);
    if !request.is_start {
        let plan = operation.plan(&requester, &input, &host)?;
        return Ok(plan_lines(request, &plan));
    }
    if let Action::Update { is_yes, confirm } = request.action {
        let plan = operation.plan(&requester, &input, &host)?;
        check_consent(request.name, &plan, is_yes, confirm)?;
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

/// An update changes code that runs as root: it needs `--yes`, and the typed name when it asks for new permissions.
fn check_consent(
    name: &str,
    plan: &Plan<Value>,
    is_yes: bool,
    confirm: Option<&str>,
) -> Result<()> {
    if plan.confirm.is_some() && confirm.is_none() {
        return Err(Error::refused(format!(
            "{name} asks for new permissions: read them with hobnix pkg plan update {name}, then add --confirm {name}"
        )));
    }
    if plan.confirm.is_none() && !is_yes && confirm.is_none() {
        return Err(Error::refused(format!(
            "read the changes with hobnix pkg plan update {name}, then add --yes"
        )));
    }
    Ok(())
}

fn plan_lines(request: &Request<'_>, plan: &Plan<Value>) -> String {
    let name = request.name;
    let mut lines = vec!["status\tok".to_string()];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    // the notes of an update are text of the package: no control character may start a forged line
    let clean =
        |text: &str| text.replace(|found: char| found.is_control() || found == '\u{2028}', " ");
    let kind = match request.action {
        Action::Install { .. } | Action::Fetch { .. } => "note",
        Action::Update { .. } => "diff",
    };
    lines.extend(
        plan.notes
            .iter()
            .map(|note| format!("{kind}\t{}", clean(note))),
    );
    let permissions = plan.facts.get("permissions").and_then(Value::as_array);
    for permission in permissions.into_iter().flatten().filter_map(Value::as_str) {
        lines.push(format!("danger\tnew permission: {}", clean(permission)));
    }
    if let Some(confirm) = &plan.confirm {
        lines.push(format!("confirm_name\t{confirm}"));
    }
    let command = match request.action {
        Action::Install { .. } => format!("install {name}"),
        Action::Update { .. } => format!("update {name}"),
        Action::Fetch { repository: None } => "fetch".to_string(),
        Action::Fetch {
            repository: Some(repository),
        } => format!("fetch {repository}"),
    };
    lines.push(format!("command\ths pkg {command}"));
    lines.push("long\tyes".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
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
                action: Action::Install {
                    repository: Some("mine"),
                },
                name: "files",
            }
        );
        let updating = words(&["start", "update", "files", "--confirm", "files"]);
        assert_eq!(
            parse(&updating).expect("words").action,
            Action::Update {
                is_yes: false,
                confirm: Some("files"),
            }
        );
        assert_eq!(
            parse(&words(&["plan", "fetch"])).expect("words").action,
            Action::Fetch { repository: None }
        );
        assert!(parse(&words(&["plan", "install"])).is_err());
        assert!(parse(&words(&["start", "update", "files", "--force"])).is_err());
    }
}

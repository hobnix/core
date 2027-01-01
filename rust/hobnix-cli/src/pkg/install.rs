//! `hobnix pkg plan|start install <name> [--repo R]`, `pkg plan|start update <name> [--yes | --confirm <name>]` and
//! `pkg plan|start fetch [<repository>]` and `pkg plan|start remove <name>`,
//! `pkg plan|start repo-add <name> <url>|repo-remove <name>`: the operations of the same
//! names. The signing key of `start repo-add` is one line on standard input. `secret-set` is in secret.rs. `plan` says what would happen, `start` runs it as a core job; an update starts only with `--yes`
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
use std::io::{BufRead, Read};

/// A public key line is far shorter.
const KEY_LIMIT: u64 = 16 * 1024;

const USAGE: &str = "usage: hobnix pkg plan|start install <name> [--repo <repository>]\n\
                     hobnix pkg plan|start update <name> [--yes | --confirm <name>]\n\
                     hobnix pkg plan|start fetch [<repository>]\n\
                     hobnix pkg plan|start remove <name> [--confirm <name>]\n\
                     hobnix pkg plan|start repo-add <name> <url> [--confirm <name>]\n\
                     hobnix pkg plan|start repo-remove <name> [--confirm <name>]";

/// What the words ask for.
#[derive(Debug, PartialEq, Eq)]
struct Request<'a> {
    is_start: bool,
    action: Action<'a>,
    /// The package or the repository; empty for a fetch.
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
    Remove {
        confirm: Option<&'a str>,
    },
    RepositoryAdd {
        url: &'a str,
        confirm: Option<&'a str>,
    },
    RepositoryRemove {
        confirm: Option<&'a str>,
    },
}

/// `[--confirm <name>]`.
fn confirmed<'a>(rest: &[&'a str]) -> Result<Option<&'a str>> {
    match rest {
        [] => Ok(None),
        ["--confirm", typed] => Ok(Some(*typed)),
        _ => Err(Error::refused(USAGE)),
    }
}

/// The signing key: one line on standard input.
fn key_line() -> Result<String> {
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .take(KEY_LIMIT)
        .read_line(&mut line)
        .map_err(|error| Error::failed(format!("the key cannot be read: {error}")))?;
    Ok(line.trim().to_string())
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
        [verb, "remove", name, rest @ ..] => {
            let confirm = confirmed(rest)?;
            (*verb, *name, Action::Remove { confirm })
        }
        [verb, "repo-add", name, url, rest @ ..] => {
            let confirm = confirmed(rest)?;
            (*verb, *name, Action::RepositoryAdd { url, confirm })
        }
        [verb, "repo-remove", name, rest @ ..] => {
            let confirm = confirmed(rest)?;
            (*verb, *name, Action::RepositoryRemove { confirm })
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

/// The input of the operation.
fn input_of(request: &Request<'_>) -> Result<Value> {
    let mut input = Map::new();
    let mut put = |key: &str, value: Option<&str>| {
        if let Some(value) = value {
            input.insert(key.to_string(), Value::String(value.to_string()));
        }
    };
    put("name", Some(request.name).filter(|name| !name.is_empty()));
    match request.action {
        Action::Install { repository } | Action::Fetch { repository } => put("repo", repository),
        Action::Update { confirm, .. }
        | Action::Remove { confirm }
        | Action::RepositoryRemove { confirm } => {
            put("confirm", confirm);
        }
        Action::RepositoryAdd { url, confirm } => {
            put("url", Some(url));
            put("confirm", confirm);
            if request.is_start {
                put("key", Some(&key_line()?));
            }
        }
    }
    Ok(Value::Object(input))
}

fn answer(request: &Request<'_>, config: &Config) -> Result<String> {
    let called = match request.action {
        Action::Install { .. } => "pkg install",
        Action::Update { .. } => "pkg update",
        Action::Fetch { .. } => "pkg fetch",
        Action::Remove { .. } => "pkg remove",
        Action::RepositoryAdd { .. } => "pkg repo add",
        Action::RepositoryRemove { .. } => "pkg repo remove",
    };
    let operation = ops::find(called)
        .ok_or_else(|| Error::failed(format!("there is no operation {called}")))?;
    let input = input_of(request)?;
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
        Action::Remove { .. } | Action::RepositoryAdd { .. } | Action::RepositoryRemove { .. } => {
            "danger"
        }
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
        Action::Install { .. } => Some(format!("install {name}")),
        Action::Update { .. } => Some(format!("update {name}")),
        Action::Fetch { repository: None } => Some("fetch".to_string()),
        Action::Fetch {
            repository: Some(repository),
        } => Some(format!("fetch {repository}")),
        // these need the key or a typed name, which a command line to copy does not carry
        Action::Remove { .. } | Action::RepositoryAdd { .. } | Action::RepositoryRemove { .. } => {
            None
        }
    };
    lines.extend(command.map(|command| format!("command\ths pkg {command}")));
    lines.push("long\tyes".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

/// `status refused`, one `reason` line per line of the text, and the code when the refusal has one.
pub(super) fn refused_lines(error: &Error) -> String {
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

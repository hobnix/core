//! `hobnix ops --list | plan <name> ... | start <name> ...`: the changes packages declare as `[[operation]]` (ADR 0045), written as
//! the lines of `hs sys ops list|plan|start`. Words: `--set field=value` (repeats), `--confirm <name>` (start) and `--role <role>`,
//! which the web interface appends so that the core checks the person's own role.

use crate::ct::power::asker;
use crate::ct::requester;
use crate::jobs;
use crate::output;
use hobnix_core::jobs::RequestId;
use hobnix_core::ops::packaged::{self, Packaged, StartWith};
use hobnix_core::ops::{FrontEnd, Plan, Requester, Role};
use hobnix_core::runner::{KernelLocker, LogEvents, Origin, Started, StoreBook};
use hobnix_core::system::{Config, Host, UnitName};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::Value;

const USAGE: &str =
    "usage: hobnix ops --list | plan|start <name> [--set field=value]... [--confirm <name>]";

/// The words of a plan or a start.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked<'a> {
    name: &'a str,
    set: Vec<&'a str>,
    confirm: Option<&'a str>,
    role: Option<Role>,
}

fn parse(words: &[String]) -> Result<Asked<'_>> {
    let [name, options @ ..] = words else {
        return Err(Error::refused(USAGE));
    };
    let mut asked = Asked {
        name,
        ..Asked::default()
    };
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let value = options.next().ok_or_else(|| Error::refused(USAGE))?;
        match option.as_str() {
            "--set" => asked.set.push(value),
            "--confirm" => asked.confirm = Some(value),
            "--role" => asked.role = Some(role_of(value)?),
            _ => return Err(Error::refused(USAGE)),
        }
    }
    Ok(asked)
}

fn role_of(word: &str) -> Result<Role> {
    [Role::Viewer, Role::AppManager, Role::Admin]
        .into_iter()
        .find(|role| role.word() == word)
        .ok_or_else(|| Error::refused(USAGE))
}

/// The requester of the words: the role the web interface named can only lower the one a local caller has.
fn requester_of(role: Option<Role>) -> Requester {
    let variable = |name: &str| std::env::var(name).ok();
    match role {
        Some(role) => {
            let login = asker(variable).initiator;
            Requester::person(login, role, FrontEnd::Web)
        }
        None => requester(variable),
    }
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let host = Host::from_config(config);
    match args {
        [word] if word == "--list" => list(&host),
        [verb, rest @ ..] if verb == "plan" || verb == "start" => {
            let answer = parse(rest).and_then(|asked| {
                if verb == "plan" {
                    plan(&asked, &host)
                } else {
                    start(&asked, &host, config)
                }
            });
            match answer {
                Ok(lines) => {
                    output::answer(&lines)?;
                    Ok(EXIT_OK)
                }
                Err(error @ Error::Refused(_)) => {
                    let reason = error.message().replace(['\n', '\t'], " ");
                    output::answer(&format!("status\trefused\nreason\t{reason}\n"))?;
                    Ok(EXIT_REFUSED)
                }
                Err(error) => Err(error),
            }
        }
        _ => Err(Error::refused(USAGE)),
    }
}

/// `name<TAB>role<TAB>destructive yes|no<TAB>summary`, one line per change.
fn list(host: &Host) -> Result<u8> {
    let mut lines = String::new();
    for operation in packaged::changes(host)? {
        let destructive = if operation.is_destructive() {
            "yes"
        } else {
            "no"
        };
        let role = operation.role().word();
        for field in [operation.name(), role, destructive] {
            lines.push_str(field);
            lines.push('\t');
        }
        lines.push_str(operation.summary());
        lines.push('\n');
    }
    output::answer(&lines)?;
    Ok(EXIT_OK)
}

fn operation(asked: &Asked<'_>, host: &Host) -> Result<(Packaged, Value)> {
    let operation = packaged::find(host, asked.name)?
        .ok_or_else(|| Error::refused(format!("no operation is called {}", asked.name)))?;
    let input = operation.input_from(&asked.set)?;
    Ok((operation, input))
}

fn plan(asked: &Asked<'_>, host: &Host) -> Result<String> {
    let (operation, input) = operation(asked, host)?;
    let plan = operation.plan(&requester_of(asked.role), &input, host)?;
    Ok(plan_lines(&operation, &plan))
}

fn plan_lines(operation: &Packaged, plan: &Plan<Value>) -> String {
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\t{}", operation.summary()),
    ];
    let kind = if operation.is_destructive() {
        "danger"
    } else {
        "step"
    };
    lines.extend(plan.steps.iter().map(|step| format!("{kind}\t{step}")));
    if let Some(confirm) = &plan.confirm {
        lines.push(format!("confirm_name\t{confirm}"));
    }
    lines.push("long\tyes".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

fn start(asked: &Asked<'_>, host: &Host, config: &Config) -> Result<String> {
    let (operation, input) = operation(asked, host)?;
    let from = asker(|name| std::env::var(name).ok());
    let store = jobs::open_store()?;
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host,
    };
    let desk = StoreBook {
        store: &store,
        host,
    };
    let events = LogEvents { host };
    let with = StartWith {
        origin: Origin {
            request: RequestId::from_env()?,
            source: from.source,
            initiator: &from.initiator,
        },
        typed: asked.confirm,
        desk: &desk,
        locker: &locker,
        events: &events,
    };
    let requester = requester_of(asked.role);
    let job = match operation.start(&requester, &input, host, with)? {
        Started::New { job, .. } | Started::Existing { job } => job,
    };
    let unit = UnitName::for_job(&job)?;
    Ok(format!("status\tstarted\nunit\t{}\n", unit.as_str()))
}

#[cfg(test)]
mod tests {
    use super::{Role, parse};

    fn words(text: &[&str]) -> Vec<String> {
        text.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_name_may_have_spaces_and_the_options_follow() {
        let given = words(&[
            "game world restore",
            "--set",
            "ct=web",
            "--confirm",
            "web",
            "--role",
            "app-manager",
        ]);
        let asked = parse(&given).expect("parsed");
        assert_eq!(asked.name, "game world restore");
        assert_eq!(asked.set, ["ct=web"]);
        assert_eq!(asked.confirm, Some("web"));
        assert_eq!(asked.role, Some(Role::AppManager));
    }

    #[test]
    fn an_option_without_its_value_or_unknown_is_refused() {
        for bad in [&["x", "--set"][..], &["x", "--evil", "1"], &[]] {
            assert!(parse(&words(bad)).is_err(), "{bad:?}");
        }
    }
}

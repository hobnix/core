//! `hobnix pkg plan|start bundle <name>[,<name>...]`: the operation `pkg bundle`. The lines of `plan` are those of
//! scripts/pkg-bundle.sh, byte for byte (tests/pkg-bundle-rust.sh compares them).

use super::install::refused_lines;
use crate::ct::power::asker;
use crate::ct::requester;
use crate::{jobs, output};
use hobnix_core::jobs::RequestId;
use hobnix_core::ops::{self, Launch, Plan};
use hobnix_core::runner::{KernelLocker, Origin, Started, StoreBook};
use hobnix_core::system::{Config, Host, UnitName};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use serde_json::{Value, json};

const USAGE: &str = "usage: hobnix pkg plan|start bundle <name>[,<name>...]";

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    // the web interface appends `--confirm <word>` to every start; a bundle asks for none
    let (verb, names) = match words.as_slice() {
        [verb, "bundle", names] | [verb, "bundle", names, "--confirm", _] => (*verb, *names),
        _ => return Err(Error::refused(USAGE)),
    };
    let (lines, code) = match answer(verb == "start", &json!({ "names": names }), config) {
        Ok(lines) => (lines, EXIT_OK),
        Err(error) => (refused_lines(&error), EXIT_REFUSED),
    };
    output::answer(&lines)?;
    Ok(code)
}

fn answer(is_start: bool, input: &Value, config: &Config) -> Result<String> {
    let operation =
        ops::find("pkg bundle").ok_or_else(|| Error::failed("there is no operation pkg bundle"))?;
    let requester = requester(|name| std::env::var(name).ok());
    let host = Host::from_config(config);
    if !is_start {
        let plan = operation.plan(&requester, input, &host)?;
        return Ok(plan_lines(&plan));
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
    let launch = Launch {
        origin,
        credentials: &[],
    };
    let job = match operation.start_with(&requester, input, launch, &host, &desk, &locker)? {
        Started::New { job, .. } | Started::Existing { job } => job,
    };
    let unit = UnitName::for_job(&job)?;
    Ok(format!("status\tstarted\nunit\t{}\n", unit.as_str()))
}

/// The texts of a list of the plan's facts.
fn texts<'a>(plan: &'a Plan<Value>, key: &str) -> Vec<&'a str> {
    plan.facts
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn plan_lines(plan: &Plan<Value>) -> String {
    let mut lines = vec![
        "status\tok".to_string(),
        format!(
            "heading\tinstall and switch on {}",
            texts(plan, "picked").join(", ")
        ),
    ];
    let mut commands = Vec::new();
    let installs = plan.facts.get("install").and_then(Value::as_array);
    for fetch in installs.into_iter().flatten() {
        let text = |key: &str| fetch.get(key).and_then(Value::as_str).unwrap_or_default();
        lines.push(format!(
            "step\tinstall {} {} from the signed release of {}",
            text("name"),
            text("version"),
            text("repository")
        ));
        commands.push(format!("hs pkg install {}", text("name")));
    }
    // the first notes say why a package that was not asked for is in it, the others how the job runs
    let (why, how) = plan
        .notes
        .split_at(texts(plan, "why").len().min(plan.notes.len()));
    lines.extend(why.iter().map(|note| format!("note\t{note}")));
    for name in texts(plan, "enable") {
        lines.push(format!(
            "step\tswitch {name} on (machine.toml capabilities)"
        ));
        commands.push(format!("hs sys parts start enable {name}"));
    }
    lines.push("step\trebuild the server (hs rebuild): the new parts take effect".to_string());
    lines.extend(how.iter().map(|note| format!("note\t{note}")));
    commands.push("hs rebuild".to_string());
    lines.push(format!("command\t{}", commands.join("; ")));
    lines.push("long\tyes".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

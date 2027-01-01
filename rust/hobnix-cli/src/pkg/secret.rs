//! `hobnix pkg plan|start secret-set <package> <secret>`: the operation `pkg secret set`. The value is the standard input of
//! `start`, never an argument; `plan` reads none.

use super::install::refused_lines;
use crate::ct::power::asker;
use crate::ct::requester;
use crate::{jobs, output};
use hobnix_core::jobs::RequestId;
use hobnix_core::ops::{self, Launch, PACKAGE_SECRET, Plan};
use hobnix_core::runner::{KernelLocker, Origin, Started, StoreBook};
use hobnix_core::system::{Config, Host, UnitName};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result, Secret};
use serde_json::{Value, json};
use std::io::Read;

const USAGE: &str = "usage: hobnix pkg plan|start secret-set <package> <secret>";
/// `max_bytes` of lib/pkg-secret.sh, which refuses a larger value itself.
const VALUE_LIMIT: u64 = 64 * 1024 + 1;

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let [verb, "secret-set", package, secret] = words.as_slice() else {
        return Err(Error::refused(USAGE));
    };
    let input = json!({ "package": package, "secret": secret });
    let (lines, code) = match answer(*verb == "start", &input, package, secret, config) {
        Ok(lines) => (lines, EXIT_OK),
        Err(error) => (refused_lines(&error), EXIT_REFUSED),
    };
    output::answer(&lines)?;
    Ok(code)
}

/// The whole of standard input, as it is.
fn value() -> Result<Secret> {
    let mut text = String::new();
    std::io::stdin()
        .lock()
        .take(VALUE_LIMIT)
        .read_to_string(&mut text)
        .map_err(|_unreadable| Error::refused("the value cannot be read: it is not text"))?;
    if text.trim().is_empty() {
        return Err(Error::refused("no value was given on standard input"));
    }
    Ok(Secret::new(text))
}

fn answer(
    is_start: bool,
    input: &Value,
    package: &str,
    secret: &str,
    config: &Config,
) -> Result<String> {
    let operation = ops::find("pkg secret set")
        .ok_or_else(|| Error::failed("there is no operation pkg secret set"))?;
    let requester = requester(|name| std::env::var(name).ok());
    let host = Host::from_config(config);
    // every check first: the value is read only for a start that may happen
    let plan = operation.plan(&requester, input, &host)?;
    if !is_start {
        return Ok(plan_lines(&plan, package, secret));
    }
    let given = value()?;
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
    let credentials = [(PACKAGE_SECRET, &given)];
    let launch = Launch {
        origin,
        credentials: &credentials,
    };
    let job = match operation.start_with(&requester, input, launch, &host, &desk, &locker)? {
        Started::New { job, .. } | Started::Existing { job } => job,
    };
    let unit = UnitName::for_job(&job)?;
    Ok(format!("status\tstarted\nunit\t{}\n", unit.as_str()))
}

fn plan_lines(plan: &Plan<Value>, package: &str, secret: &str) -> String {
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\tset the secret {secret} of {package}"),
    ];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    lines.push(format!("command\ths pkg secret set {package} {secret}"));
    lines.push("long\tno".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

//! `hobnix users plan|start <name> <action> ...`: the changes `users lock`, `users unlock`, `users flush` and `users membership`, answered
//! with the lines of `hs sys users plan|start` (scripts/user-change.sh, which the rows keep as their fallback). `start` runs the change as a
//! core job and answers `status started` and its unit, as the script does.
//!
//! Only the plain shapes of these four actions are answered here. Every other action, and every call with an option or a name these
//! do not take, is handed to the script, which refuses or does it as before, so its words are the script's by construction.

use super::password;
use crate::ct::power::asker;
use crate::ct::requester;
use crate::{jobs, output};
use hobnix_core::jobs::RequestId;
use hobnix_core::ops::{self, CredentialName, Launch, Plan, USER_PASSWORD, UserRefusal};
use hobnix_core::runner::{KernelLocker, Origin, Started, StoreBook};
use hobnix_core::system::{Config, Host, SystemError, UnitName, hand_off};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result, Secret};
use serde_json::{Value, json};

const SCRIPT: &str = "user-change.sh";

/// What the words ask for.
struct Request<'a> {
    is_start: bool,
    action: &'a str,
    name: &'a str,
    changes: Vec<&'a str>,
    /// `<field>=<value>`, in the order of the words: the details of `user-edit` and `group-edit`.
    edits: Vec<String>,
    /// The full name and the groups of `user-add`.
    full: Option<&'a str>,
    groups: Vec<&'a str>,
}

/// The words of a call this module answers; None for any other, which the script gets.
fn parse(args: &[String]) -> Option<Request<'_>> {
    let (verb, name, action) = (args.first()?, args.get(1)?, args.get(2)?);
    if !matches!(verb.as_str(), "plan" | "start") {
        return None;
    }
    let ported = matches!(
        action.as_str(),
        "lock"
            | "unlock"
            | "flush"
            | "membership"
            | "user-edit"
            | "group-edit"
            | "password"
            | "user-add"
            | "group-add"
    );
    if !ported || !name_fits(action, name) {
        return None;
    }
    let mut changes = Vec::new();
    let mut edits = Vec::new();
    let mut full = None;
    let mut groups = Vec::new();
    let mut rest = args.get(3..).unwrap_or_default().iter();
    while let Some(option) = rest.next() {
        let value = rest.next()?;
        match option.as_str() {
            "--confirm" => {}
            "--change" if action == "membership" => changes.push(value.as_str()),
            "--full" | "--mail" if action == "user-edit" && is_plain(value) => {
                edits.push(format!("{}={value}", option.trim_start_matches("--")));
            }
            "--full" if action == "user-add" && is_plain(value) => full = Some(value.as_str()),
            "--group" if action == "user-add" && is_plain(value) => groups.push(value.as_str()),
            "--description" if action.ends_with("-edit") && is_plain(value) => {
                edits.push(format!("description={value}"));
            }
            _ => return None,
        }
    }
    if action == "membership" && changes.is_empty() {
        return None;
    }
    if action.ends_with("-edit") && edits.is_empty() {
        return None;
    }
    Some(Request {
        is_start: verb == "start",
        action,
        name,
        changes,
        edits,
        full,
        groups,
    })
}

/// Whether the core can answer for this name: no tab or line end, a name for every action but `flush`, and for a group that is plain
/// ASCII (the script's letters depend on its locale).
fn name_fits(action: &str, name: &str) -> bool {
    let is_plain_name = action != "group-add" || is_plain(name);
    (action == "flush" || !name.is_empty()) && !name.contains(['\t', '\n']) && is_plain_name
}

/// A value the core can check as the script does: ASCII without control characters (what `[[:alnum:]]` and `[[:cntrl:]]` accept depends
/// on the locale of the script), and no word that the script's note about the login name would find in it.
fn is_plain(value: &str) -> bool {
    value.is_ascii() && !value.chars().any(char::is_control) && !value.contains("--full")
}

/// The operation that answers the request, and its input.
fn operation_of(request: &Request<'_>) -> (&'static str, Value) {
    match request.action {
        "lock" => ("users lock", json!({"name": request.name})),
        "unlock" => ("users unlock", json!({"name": request.name})),
        "password" => ("users password", json!({"name": request.name})),
        "group-add" => ("users group-add", json!({"name": request.name})),
        "user-add" => (
            "users user-add",
            json!({"name": request.name, "full": request.full, "groups": request.groups}),
        ),
        "flush" => ("users flush", json!({})),
        "user-edit" => (
            "users user-edit",
            json!({"name": request.name, "edits": request.edits}),
        ),
        "group-edit" => (
            "users group-edit",
            json!({"name": request.name, "edits": request.edits}),
        ),
        _ => (
            "users membership",
            json!({"name": request.name, "changes": request.changes}),
        ),
    }
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let Some(request) = parse(args) else {
        return Err(Error::failed(hand_to_script(config, args).to_string()));
    };
    let (operation_name, input) = operation_of(&request);
    let operation = ops::find(operation_name)
        .ok_or_else(|| Error::failed(format!("there is no operation {operation_name}")))?;
    let requester = requester(|variable| std::env::var(variable).ok());
    let host = Host::from_config(config);
    let plan = match operation.plan(&requester, &input, &host) {
        Ok(plan) => plan,
        Err(error) => {
            output::answer(&refused_lines(&error))?;
            return Ok(EXIT_REFUSED);
        }
    };
    if !request.is_start {
        output::answer(&plan_lines(&plan))?;
        return Ok(EXIT_OK);
    }
    // the script reads the password only when every check has passed, and only for a start
    let password = if matches!(request.action, "password" | "user-add") {
        match password::read_line(std::io::stdin().lock()) {
            Ok(secret) => Some(secret),
            Err(missing) => {
                output::answer(&format!(
                    "status\trefused\nreason\t{}\ncode\tuser.password-missing\n",
                    missing.reason()
                ))?;
                return Ok(EXIT_REFUSED);
            }
        }
    } else {
        None
    };
    match start(
        &operation,
        &requester,
        &input,
        &host,
        config,
        password.as_ref(),
    ) {
        Ok(lines) => {
            output::answer(&lines)?;
            Ok(EXIT_OK)
        }
        Err(error) => {
            output::answer(
                "status\trefused\nreason\tthe job could not be started\ncode\tjob.start-failed\n",
            )?;
            // what went wrong goes to standard error (the lines above are the contract, this text is not)
            let written = output::error_line(format_args!("hobnix: {error}"));
            Ok(output::exit_with(written, EXIT_REFUSED))
        }
    }
}

/// Replaces this program by the script with the same words. It returns only when that could not be done.
fn hand_to_script(config: &Config, args: &[String]) -> SystemError {
    let script = config
        .script_path(SCRIPT)
        .map_or_else(|| SCRIPT.to_string(), |path| path.display().to_string());
    let mut arguments = vec![script];
    arguments.extend(args.iter().cloned());
    hand_off(config, "bash", &arguments)
}

/// The lines of the plan, in the order of the script: heading, steps, notes, command, `long no`.
fn plan_lines(plan: &Plan<Value>) -> String {
    let fact = |key: &str| {
        plan.facts
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\t{}", fact("heading")),
    ];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    let late = plan.facts.get("late_steps").and_then(Value::as_array);
    lines.extend(
        late.into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|step| format!("step\t{step}")),
    );
    lines.push(format!("command\t{}", fact("command")));
    lines.push("long\tno".to_string());
    lines.into_iter().map(|line| line + "\n").collect()
}

/// `status refused` and a `reason` for each line of the text, as the script gives the text of a dry run (no line, no reason: its message).
/// A refusal that has a code of its own adds the line `code` after them, as `refuse_code` of the script does.
fn refused_lines(error: &Error) -> String {
    let mut lines = vec!["status\trefused".to_string()];
    let reasons: Vec<String> = error
        .message()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| format!("reason\t{line}"))
        .collect();
    if reasons.is_empty() {
        lines.push("reason\tthe check failed without a message".to_string());
    }
    lines.extend(reasons);
    let coded =
        std::error::Error::source(error).and_then(|cause| cause.downcast_ref::<UserRefusal>());
    if let Some(refusal) = coded {
        lines.push(format!("code\t{}", refusal.code()));
    }
    lines.into_iter().map(|line| line + "\n").collect()
}

/// Starts the job: `status started` and its unit.
fn start(
    operation: &ops::Operation,
    requester: &ops::Requester,
    input: &Value,
    host: &Host,
    config: &Config,
    password: Option<&Secret>,
) -> Result<String> {
    let asker = asker(|name| std::env::var(name).ok());
    let origin = Origin {
        request: RequestId::from_env()?,
        source: asker.source,
        initiator: &asker.initiator,
    };
    let store = jobs::open_store()?;
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host,
    };
    let desk = StoreBook {
        store: &store,
        host,
    };
    let credentials: Vec<(CredentialName, &Secret)> = password
        .map(|secret| (USER_PASSWORD, secret))
        .into_iter()
        .collect();
    let launch = Launch {
        origin,
        credentials: &credentials,
    };
    let job = match operation.start_with(requester, input, launch, host, &desk, &locker)? {
        Started::New { job, .. } | Started::Existing { job } => job,
    };
    let unit = UnitName::for_job(&job)?;
    Ok(format!("status\tstarted\nunit\t{}\n", unit.as_str()))
}

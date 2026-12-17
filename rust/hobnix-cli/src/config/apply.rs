//! `hobnix config plan|start apply --set <key>=<value> ... [--confirm <name>]`: the operation `config apply`, answered as `hs sys config plan|start
//! apply` does (scripts/config-change.sh, which the rows keep as their fallback). It runs inline (ADR 0046 C5): `start` answers `status done` itself.

use super::set::{failure, refused, shell_word};
use crate::ct::requester;
use crate::output;
use hobnix_core::ops::{self, APPLY_SEPARATOR, Plan};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use serde_json::{Value, json};

const NAME: &str = "config apply";

/// What the arguments hold up to the first one the script refuses.
struct Parsed {
    pairs: Vec<String>,
    confirm: Option<String>,
    /// The refusal of the argument that was no `--set` or `--confirm`, with its code.
    early: Option<(&'static str, &'static str)>,
}

const ONLY_SET: &str = "apply takes only --set key=value and --confirm <name>";

fn parse(rest: &[String]) -> Parsed {
    let mut parsed = Parsed {
        pairs: Vec::new(),
        confirm: None,
        early: None,
    };
    if rest.is_empty() {
        parsed.early = Some((
            "config.args-invalid",
            "apply needs at least one --set key=value",
        ));
        return parsed;
    }
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match (word.as_str(), words.next()) {
            ("--confirm", Some(name)) => parsed.confirm = Some(name.clone()),
            ("--confirm", None) => {
                parsed.early = Some(("confirm.missing", "--confirm needs a value"));
                break;
            }
            ("--set", Some(pair)) => parsed.pairs.push(pair.clone()),
            _ => {
                parsed.early = Some(("config.args-invalid", ONLY_SET));
                break;
            }
        }
    }
    parsed
}

pub(super) fn run(args: &[String], config: &Config) -> Result<u8> {
    let parsed = parse(args.get(2..).unwrap_or_default());
    let operation =
        ops::find(NAME).ok_or_else(|| Error::failed(format!("there is no operation {NAME}")))?;
    let host = Host::from_config(config);
    let requester = requester(|variable| std::env::var(variable).ok());
    let separator = APPLY_SEPARATOR.to_string();
    let input = json!({"pairs": parsed.pairs.join(&separator), "confirm": parsed.confirm});
    if let Some((code, reason)) = parsed.early {
        // the script checks each option as it reads it, so what it refused before the bad argument comes first
        if !parsed.pairs.is_empty()
            && let Err(error) = operation.plan(&requester, &input, &host)
        {
            return failure(&error);
        }
        return refused(reason, Some(code));
    }
    let is_start = args.first().map(String::as_str) == Some("start");
    let outcome = if is_start {
        let locker = KernelLocker {
            paths: config.lock_paths(),
            host: &host,
        };
        operation
            .run_inline(&requester, &input, &host, &locker)
            .map(|()| None)
    } else {
        operation.plan(&requester, &input, &host).map(Some)
    };
    match outcome {
        Ok(Some(plan)) => plan_lines(&parsed.pairs, &plan),
        Ok(None) => {
            output::answer("status\tdone\n")?;
            Ok(EXIT_OK)
        }
        Err(error) => failure(&error),
    }
}

/// The lines of the script: the heading with the number of options, a step for each, the lines of the options, the command and the notes.
fn plan_lines(pairs: &[String], plan: &Plan<Value>) -> Result<u8> {
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\tchange {} settings", pairs.len()),
    ];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    let extra = plan
        .facts
        .get("lines")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for line in extra {
        let text = |name: &str| line.get(name).and_then(Value::as_str).unwrap_or_default();
        lines.push(format!("{}\t{}", text("kind"), text("text")));
    }
    let words: Vec<String> = pairs
        .iter()
        .map(|pair| format!("--set {}", shell_word(pair)))
        .collect();
    let command = if words.is_empty() {
        String::new()
    } else {
        format!(" {}", words.join(" "))
    };
    lines.push(format!("command\ths sys config start apply{command}"));
    lines.extend(plan.notes.iter().map(|note| format!("note\t{note}")));
    lines.push("long\tno".to_string());
    output::answer(
        &lines
            .into_iter()
            .map(|line| line + "\n")
            .collect::<String>(),
    )?;
    Ok(EXIT_OK)
}

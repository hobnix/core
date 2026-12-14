//! `hobnix secrets plan|start ...`: reads the words, calls hobnix-core and writes the lines vault-change.sh wrote.

use crate::output;
use hobnix_core::secrets::{self, Action, Paths, Plan, SecretName};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};

const USAGE: &str =
    "usage: vault-change.sh plan|start header-backup|move [<name>...]|close|secrets-fix";

/// The error code (scripts/lib/error-codes.tsv) of a refusal and the fix its catalogue row names, as `refuse_code` in vault-change.sh
/// prints them. Matched on the reason because hobnix-core words its refusals the same as the script.
fn code_of(reason: &str) -> (&'static str, Option<&'static str>) {
    if reason.starts_with("unknown action") {
        ("action.unknown", None)
    } else if reason.starts_with("unknown option") {
        ("option.unknown", None)
    } else if reason.ends_with("needs a value") {
        ("vault.value-missing", None)
    } else if reason == "unexpected extra arguments" {
        ("vault.args-unexpected", None)
    } else if reason.ends_with("is not a name of a secret") {
        ("vault.name-invalid", None)
    } else if reason == "The vault is closed already." {
        ("vault.closed-already", None)
    } else if reason.starts_with("The vault is closed") {
        ("vault.locked", Some("hs vault open"))
    } else if reason.starts_with("There is no vault") {
        ("vault.missing", Some("hs vault init"))
    } else if reason.starts_with("type the word") {
        ("confirm.missing", None)
    } else {
        ("job.start-failed", None)
    }
}

fn refused(reason: &str) -> String {
    let (code, fix) = code_of(reason);
    let fix = fix.map_or(String::new(), |fix| format!("fix\t{fix}\n"));
    format!("status\trefused\nreason\t{reason}\n{fix}code\t{code}\n")
}

fn plan_lines(plan: &Plan) -> String {
    let mut lines = vec![
        "status\tok".to_string(),
        format!("heading\t{}", plan.heading),
    ];
    lines.extend(plan.steps.iter().map(|step| format!("step\t{step}")));
    lines.extend(
        plan.dangers
            .iter()
            .map(|danger| format!("danger\t{danger}")),
    );
    lines.extend(plan.note.map(|note| format!("note\t{note}")));
    lines.push(format!("command\t{}", plan.command));
    lines.extend(
        plan.confirm_name
            .map(|name| format!("confirm_name\t{name}")),
    );
    lines.push(format!("long\t{}", if plan.long { "yes" } else { "no" }));
    lines.into_iter().map(|line| line + "\n").collect()
}

/// The action (with its names) and the typed word, or the reason to refuse.
fn parse(args: &[String]) -> std::result::Result<(Action, Option<String>), String> {
    let mut action = Action::parse(args.get(1).map_or("", String::as_str))
        .ok_or_else(|| "unknown action (header-backup, move, close or secrets-fix)".to_string())?;
    let mut names: Vec<SecretName> = Vec::new();
    let mut confirm = None;
    let mut i = 2;
    while let Some(argument) = args.get(i) {
        if argument == "--confirm" {
            let value = args
                .get(i + 1)
                .ok_or_else(|| "--confirm needs a value".to_string())?;
            confirm = Some(value.clone());
            i += 2;
        } else if argument.starts_with('-') {
            return Err(format!("unknown option {argument}"));
        } else {
            if !matches!(action, Action::Move(_)) {
                return Err("unexpected extra arguments".into());
            }
            let name = SecretName::parse(argument)
                .ok_or_else(|| format!("'{argument}' is not a name of a secret"))?;
            names.push(name);
            i += 1;
        }
    }
    if matches!(action, Action::Move(_)) {
        action = Action::Move(names);
    }
    Ok((action, confirm))
}

/// `args` = everything after `secrets`. Returns the exit code.
pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let verb = args.first().map_or("", String::as_str);
    if verb != "plan" && verb != "start" {
        return Ok(output::exit_with(output::error_line(USAGE), EXIT_REFUSED));
    }
    let (action, confirm) = match parse(args) {
        Ok(parsed) => parsed,
        Err(reason) => {
            output::answer(&refused(&reason))?;
            return Ok(EXIT_REFUSED);
        }
    };
    let paths = Paths::from_config(config)?;
    let host = Host::from_config(config);
    let answer = if verb == "plan" {
        secrets::plan(&action, &paths, &host).map(|plan| plan_lines(&plan))
    } else {
        secrets::start(&action, confirm.as_deref(), &paths, &host)
            .map(|unit| format!("status\tstarted\nunit\t{unit}\n"))
    };
    match answer {
        Ok(text) => {
            output::answer(&text)?;
            Ok(EXIT_OK)
        }
        Err(Error::Refused(message) | Error::Failed(message)) => {
            output::answer(&refused(message.message()))?;
            Ok(EXIT_REFUSED)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hobnix_core::secrets::JobSpec;

    #[test]
    fn a_plan_with_every_field_is_written_in_a_fixed_order() {
        let plan = Plan {
            heading: "h",
            steps: vec!["one".into(), "two".into()],
            dangers: vec!["d1", "d2"],
            note: Some("n"),
            command: "c".into(),
            confirm_name: Some("w"),
            long: true,
            job: JobSpec {
                slug: String::new(),
                description: String::new(),
                argv: Vec::new(),
            },
        };
        assert_eq!(
            plan_lines(&plan),
            "status\tok\nheading\th\nstep\tone\nstep\ttwo\ndanger\td1\ndanger\td2\nnote\tn\ncommand\tc\nconfirm_name\tw\nlong\tyes\n"
        );
    }
}

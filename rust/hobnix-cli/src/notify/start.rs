//! `hobnix notify start add|set|remove|test|migrate ...`: what `hs sys notify start` (scripts/notify-change.sh) does once the plan allows it.
//! `remove` and `migrate` are done here (the core writes the channel files, ADR 0046 C5); `add`, `set` and `test` still run
//! `notify-channel.sh` unchanged, with the secret on its input only. The answer is `status done`, or `status refused` and a reason without
//! a code.

use super::plan::refusal;
use crate::ct::requester;
use hobnix_core::ops::{self, NotifyAction, NotifyRequest};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Secret};
use serde_json::json;

fn refused(reason: &str) -> (String, u8) {
    (format!("status\trefused\nreason\t{reason}\n"), EXIT_REFUSED)
}

/// The last line of an output with something on it, without the blanks and the mark `fail` puts in front: the reason of a refusal.
fn last_reason(output: &str) -> String {
    let line = output
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim_start();
    let line = line
        .strip_prefix(['\u{2717}', '!'])
        .map_or(line, str::trim_start);
    line.to_string()
}

/// The words of `notify-channel.sh` for the request, as `run=(...)` of the script builds them.
fn script_words(request: &NotifyRequest) -> Vec<String> {
    let mut words = vec![request.action.word().to_string()];
    if request.action != NotifyAction::Migrate {
        words.push(request.name.clone());
    }
    let mut option = |flag: &str, value: &str| {
        if !value.is_empty() {
            words.extend([flag.to_string(), value.to_string()]);
        }
    };
    if request.action == NotifyAction::Add {
        option("--provider", &request.provider);
    }
    option("--min-priority", &request.min_priority);
    option("--quiet", &request.quiet);
    option("--enabled", &request.enabled);
    option("--categories", &request.categories);
    for pair in &request.sets {
        words.extend(["--set".to_string(), pair.clone()]);
    }
    for key in &request.secrets {
        words.extend(["--secret".to_string(), key.clone()]);
    }
    if request.action == NotifyAction::Remove {
        words.push("--yes".to_string());
    }
    words
}

/// Hands the change to `notify-channel.sh`: the secret goes on its input, one line.
fn delegate(request: &NotifyRequest, host: &Host) -> (String, u8) {
    let words = script_words(request);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let input = request
        .secret
        .as_ref()
        .map(|secret| Secret::new(format!("{}\n", secret.expose())));
    let (code, output) = host.scripts().channel_script(&words, input.as_ref());
    if code == 0 {
        ("status\tdone\n".to_string(), EXIT_OK)
    } else {
        refused(&last_reason(&output))
    }
}

/// Does the change in this process.
fn inline(name: &str, input: &serde_json::Value, host: &Host, config: &Config) -> (String, u8) {
    let Some(operation) = ops::find(name) else {
        return refused(&format!("there is no operation {name}"));
    };
    let locker = KernelLocker {
        paths: config.lock_paths(),
        host,
    };
    let requester = requester(|variable| std::env::var(variable).ok());
    match operation.run_inline(&requester, input, host, &locker) {
        Ok(()) => ("status\tdone\n".to_string(), EXIT_OK),
        Err(error) => refused(error.message().lines().next().unwrap_or_default()),
    }
}

/// The start of an allowed plan.
pub(super) fn run(request: &NotifyRequest, confirm: &str, config: &Config) -> (String, u8) {
    if request.action == NotifyAction::Remove && confirm != request.name {
        return refusal(
            "confirm.missing",
            &format!("type the name of the channel to confirm: {}", request.name),
        );
    }
    let host = Host::from_config(config);
    match request.action {
        NotifyAction::Remove => inline(
            "notify remove",
            &json!({"name": request.name}),
            &host,
            config,
        ),
        NotifyAction::Migrate => inline("notify migrate", &json!({}), &host, config),
        NotifyAction::Add | NotifyAction::Set | NotifyAction::Test => delegate(request, &host),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_is_the_last_line_with_text_without_its_mark() {
        assert_eq!(
            last_reason("  \u{2717} There is no channel called x.\n\n"),
            "There is no channel called x."
        );
        assert_eq!(last_reason("ok\n  ! cancelled\n"), "cancelled");
        assert_eq!(last_reason("plain\n"), "plain");
        assert_eq!(last_reason(""), "");
    }
}

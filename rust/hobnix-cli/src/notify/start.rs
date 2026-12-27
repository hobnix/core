//! `hobnix notify start add|set|remove|test|migrate ...`: what `hs sys notify start` (scripts/notify-change.sh) does once the plan allows it.
//! The core does every action (ADR 0046 C5); `scripts/notify-change.sh` stays the way back of the row. The answer is `status done`, or `status refused` and a reason without
//! a code.

use super::plan::refusal;
use crate::ct::requester;
use hobnix_core::ops::{self, NotifyAction, NotifyRequest};
use hobnix_core::runner::KernelLocker;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, EXIT_REFUSED};
use serde_json::json;

fn refused(reason: &str) -> (String, u8) {
    (format!("status\trefused\nreason\t{reason}\n"), EXIT_REFUSED)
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
        NotifyAction::Add | NotifyAction::Set | NotifyAction::Test => {
            match ops::start_notify(&host, request) {
                Ok(()) => ("status\tdone\n".to_string(), EXIT_OK),
                Err(error) => refused(&error.to_string()),
            }
        }
    }
}

//! `health ack`, `health unack` and `health resume`: silence a problem until it clears, take that back, and lift the pause of the bulk jobs. The
//! plans have the lines of `hs sys health plan ack|unack|resume` (scripts/health-change.sh), the starts do what scripts/health-ack.sh does: they
//! append to or rewrite the list of acknowledgements (`/var/lib/hs/health-ack`), tell the events `health.acked` and `health.unacked` and remove
//! the pause marker. They are quick changes of small files and run in the process of their caller (ADR 0046 C5).
//!
//! There is no lock: the script takes none, and a byte-for-byte port keeps it so (decision of the orchestrator, ADR 0035). An acknowledgement
//! written while the health check prunes the list can be lost; the lock is an item of 0.16 (#1775).
//!
//! The plan reads the problems, but leaves no record of a list run (the file of the times, the events): the script's plan does, as a side
//! effect of `health-check.sh --list`, which a plan must not do (ADR 0036 OP7).

mod ack;
mod refusal;
mod resume;
#[cfg(test)]
mod tests;
mod unack;

use crate::health::is_acked;
use crate::ops::{AfterInterrupt, CancelClass, ChangeDeclaration, Danger, RunMode, TimeRule};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

pub(crate) use ack::HealthAck;
pub use refusal::{HealthRefusal, check_for, check_id, check_note};
pub(crate) use resume::HealthResume;
pub(crate) use unack::HealthUnack;

/// The quick change of a small file that runs in the process of its caller (ADR 0046 C5).
pub(super) const FILE_CHANGE: ChangeDeclaration = ChangeDeclaration {
    run: RunMode::Inline,
    danger: Danger::Normal,
    cancel: CancelClass::Never,
    push_on_success: false,
    time_rule: TimeRule::Limit { seconds: 60 },
    after_interrupt: AfterInterrupt::SafeToRepeat,
};

/// What the plans found: the lines they show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChangeFacts {
    /// The heading of the plan.
    pub(crate) heading: String,
    /// The command line of the script, as the plan names it.
    pub(crate) command: String,
}

/// The seconds now, as `date +%s` says.
pub(super) fn now(host: &Host) -> Result<i64> {
    Ok(i64::try_from(host.health_state().now_seconds()?).unwrap_or(i64::MAX))
}

/// `add_ack`: a row for the problem unless one is in force; the event `health.acked`.
pub(super) fn add_ack(host: &Host, id: &str, until: &str, note: &str) -> Result<()> {
    let state = host.health_state();
    if !state.acks_writable()? {
        return Err(Error::refused(format!(
            "Cannot write {}: run it with sudo.",
            state.acks_path()?
        )));
    }
    if is_acked(host, id, now(host)?)? {
        return Ok(());
    }
    let who = state.actor()?;
    let note: String = note
        .chars()
        .map(|character| {
            if matches!(character, '\t' | '\r' | '\n') {
                ' '
            } else {
                character
            }
        })
        .take(200)
        .collect();
    let note = if note.is_empty() {
        "-".to_string()
    } else {
        note
    };
    let line = format!("{id}\t{}\t{until}\t{who}\t{note}\n", now(host)?);
    if !state.append_ack(&line)? {
        return Ok(());
    }
    // best effort, as `event_emit`
    drop(host.scripts().emit_event(
        "health.acked",
        id,
        &format!("Acknowledged by {who}"),
        None,
        Some(&format!("{{\"who\":\"{who}\",\"until\":\"{until}\"}}")),
    ));
    Ok(())
}

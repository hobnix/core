//! The end of a real run of `scripts/health-check.sh` (`hobnix health report`): the heartbeat, the messages the quiet hours held back, the
//! decision whether to send, the message and `health.state`. The script keeps every check and every automatic reaction and hands its open
//! problems over. On any error the script does this part itself, so a failure here never loses an alarm.

use super::{Problem, dry_run};
use crate::ops::{SendWords, notify_send};
use crate::system::Host;
use crate::{Error, Result};

/// What the script hands over.
#[derive(Debug, Clone, Default)]
pub struct ReportRun {
    /// The problems that are not acknowledged, in the order of the script.
    pub open: Vec<Problem>,
    /// How many problems are acknowledged.
    pub acked: usize,
    /// Whether the heartbeat goes out (the script sends none without `curl`).
    pub with_heartbeat: bool,
}

/// Sends one message as `notify.sh` does; a message nobody took is an error only when the caller is strict.
fn send(host: &Host, words: &SendWords) -> Result<()> {
    match notify_send(host, words)? {
        Some(0) => Ok(()),
        _ => Err(Error::failed("the message was not taken")),
    }
}

/// Does the rest of the run and gives the lines the script prints after its list of problems. `heartbeat_host` is the same machine with the
/// shorter time limit of the heartbeat. `is_strict` is `HS_NOTIFY_STRICT`.
///
/// # Errors
/// `health.state` cannot be written (nothing has been done then), or a read, a send or the write failed.
pub fn report(
    host: &Host,
    heartbeat_host: &Host,
    run: &ReportRun,
    is_strict: bool,
) -> Result<String> {
    let state = host.health_state();
    if !state.message_state_writable()? {
        return Err(Error::refused("health.state cannot be written"));
    }
    let now = state.check_seconds()?;
    let open: Vec<&Problem> = run.open.iter().collect();
    if run.with_heartbeat {
        let name = state.host_name()?;
        let words = SendWords {
            category: "heartbeat".to_string(),
            args: vec![
                format!("{name} alive"),
                format!("alive, {} problem(s)", open.len()),
            ],
            is_strict,
            ..SendWords::default()
        };
        // the heartbeat never fails the check
        drop(notify_send(heartbeat_host, &words));
    }
    let flush = SendWords {
        flush: true,
        is_strict,
        ..SendWords::default()
    };
    drop(notify_send(host, &flush));
    let decision = dry_run::decide(host, &open, run.acked, now)?;
    let Some([title, message, priority, category]) = decision.message else {
        return Ok(decision.lines);
    };
    let keys = if category == "problem" {
        open.iter()
            .map(|problem| problem.key.as_str())
            .collect::<Vec<_>>()
            .join(",")
    } else {
        String::new()
    };
    let words = SendWords {
        category,
        args: vec![title, message, priority],
        keys,
        is_strict,
        ..SendWords::default()
    };
    send(host, &words)?;
    state.write_message_state(&format!("{now}\n{}\n", decision.keys))?;
    Ok(decision.lines)
}

#[cfg(test)]
mod tests;

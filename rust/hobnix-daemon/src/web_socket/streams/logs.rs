//! `_logs_stream` and `log_follow_words` of scripts/web-serve.py (D15): a log as server-sent lines, from `hs sys ... follow`, one program
//! per stream, killed when the page goes, the session ends, the time is over or the end is reached. The checks come in the order of
//! Python: the session, the kind and the values (each against the pattern of the read it replaces), the role of that read, the caps
//! per user and in all, then the program.

use super::UserSlots;
use crate::web_socket::auth::Signin;
use hobnix_core::api::socket::{LogLine, LogStreamRequest, StreamOpened};
use hobnix_core::system::{Followed, Host, LineFollower};
use std::io;
use std::time::{Duration, Instant};

/// Seconds a stream waits for a line before it looks at the client again (`HS_WEB_LOGS_TICK`).
pub const TICK: Duration = Duration::from_secs(1);

/// A stream ends after this long (`HS_WEB_STREAM_HOURS`, 6).
const MAX_AGE: Duration = Duration::from_hours(6);

/// Quiet ticks before a ping (`HS_WEB_LOGS_PING`).
const PING_AFTER: u32 = 15;

/// Lines in one batch.
const BATCH: usize = 500;

/// `lines` may be 1 to this many.
const MAX_LINES: u32 = 2000;

/// The value of `key` as `parse_qs` gives it: the first one, else `default`.
fn value<'a>(query: &'a [(String, String)], key: &str, default: &'a str) -> &'a str {
    query
        .iter()
        .find(|(name, text)| name == key && !text.is_empty())
        .map_or(default, |(_, text)| text.as_str())
}

/// `[0-9]{1,4}` and 1 to 2000, else None.
fn count(text: &str) -> Option<u32> {
    let number = (text.len() <= 4 && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()?;
    (1..=MAX_LINES).contains(&number).then_some(number)
}

/// An instance name: `[A-Za-z0-9][A-Za-z0-9._:@-]{0,63}`.
fn is_instance(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:@-".contains(&byte))
}

/// An app: `[a-z0-9][a-z0-9_-]{0,40}`.
fn is_app(text: &str) -> bool {
    (1..=41).contains(&text.len())
        && text
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte))
}

/// A journal unit: `[a-z0-9-]{1,32}`.
fn is_unit(text: &str) -> bool {
    (1..=32).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// The words after `hs sys` of a log stream, or None when the kind or a value is not valid.
pub(crate) fn follow_words(kind: &str, query: &[(String, String)]) -> Option<Vec<String>> {
    let lines = count(value(query, "lines", "200"))?.to_string();
    let words: Vec<&str> = match kind {
        "ct" => {
            let target = value(query, "target", "");
            if !is_instance(target) {
                return None;
            }
            vec!["ct", "follow", target, &lines]
        }
        "docker" => {
            let target = value(query, "target", "");
            if !is_app(target) {
                return None;
            }
            vec!["docker", "follow", target, &lines]
        }
        "events" => vec!["state", "events-follow", &lines],
        "system" => {
            let unit = value(query, "unit", "all");
            let level = value(query, "level", "info");
            if !is_unit(unit) || !matches!(level, "err" | "warning" | "info") {
                return None;
            }
            vec![
                "logs", "follow", "--unit", unit, "--level", level, "--lines", &lines,
            ]
        }
        _ => return None,
    };
    Some(words.into_iter().map(str::to_owned).collect())
}

/// An open log stream: the program that follows, and the slot it holds.
pub struct OpenedLog {
    follower: Box<dyn LineFollower>,
    _slot: super::UserSlot,
}

impl std::fmt::Debug for OpenedLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenedLog").finish_non_exhaustive()
    }
}

/// Checks the request, takes a slot and starts the program.
///
/// # Errors
/// The [`StreamOpened`] to answer with instead of `Open`.
pub(super) fn open_log(
    slots: &UserSlots,
    signin: &Signin,
    host: &Host,
    request: &LogStreamRequest,
) -> Result<OpenedLog, StreamOpened> {
    let principal = signin
        .authenticate(&request.credential, &request.client, false)
        .map_err(|refusal| StreamOpened::Refused { refusal })?;
    let words = follow_words(&request.kind, &request.query).ok_or(StreamOpened::Unknown)?;
    // the role of the read it replaces: `ct logs`, `docker logs`, `logs show`, `state events`
    let keep = if matches!(request.kind.as_str(), "ct" | "docker") {
        3
    } else {
        2
    };
    let wanted: Vec<&str> = words.iter().take(keep).map(String::as_str).collect();
    signin
        .allowed(&principal, &wanted, false, &[])
        .map_err(|refusal| StreamOpened::Refused { refusal })?;
    let slot = slots.take(&principal.user).ok_or(StreamOpened::Full)?;
    let follower = host
        .scripts()
        .sys_follow(&words, &principal.actor())
        .map_err(|_error| StreamOpened::Unavailable)?;
    Ok(OpenedLog {
        follower,
        _slot: slot,
    })
}

/// Batches the lines of the program until it ends, the session is gone or [`MAX_AGE`] is over, and writes them. Ends with [`LogLine::End`]
/// when the program ended; dropping `opened` kills the program.
pub(super) fn run_log(
    mut opened: OpenedLog,
    signin: &Signin,
    request: &LogStreamRequest,
    tick: Duration,
    mut write: impl FnMut(&LogLine) -> io::Result<()>,
) {
    let started = Instant::now();
    let (mut quiet, mut done) = (0_u32, false);
    while !done && started.elapsed() < MAX_AGE {
        let mut batch = Vec::new();
        let mut wait = tick;
        while batch.len() < BATCH {
            match opened.follower.next_line(wait) {
                Followed::Line(line) => batch.push(line),
                Followed::Ended => {
                    done = true;
                    break;
                }
                Followed::Nothing => break,
            }
            // what is there is taken at once, without waiting for more
            wait = Duration::ZERO;
        }
        // signed out, expired or locked: the stream ends like the polling would get a 401
        if signin
            .authenticate(&request.credential, &request.client, false)
            .is_err()
        {
            return;
        }
        let line = if batch.is_empty() {
            quiet += 1;
            (quiet.is_multiple_of(PING_AFTER) && !done).then_some(LogLine::Ping)
        } else {
            quiet = 0;
            Some(LogLine::Lines { lines: batch })
        };
        if let Some(line) = line
            && write(&line).is_err()
        {
            return;
        }
    }
    if done {
        // a failed write of the end is nobody's loss
        let _written = write(&LogLine::End);
    }
}

#[cfg(test)]
mod tests;

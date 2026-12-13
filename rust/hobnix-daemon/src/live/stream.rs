//! One connection to an event stream (`DockerWatch.follow`): lines in, bursts out. A line that is JSON is an event and asks for a
//! refresh when the handler accepts it; any other line is the error text of `incus` or `docker`. The stream is up when it printed an event, or
//! when it is still alive a short time after its start without any error text (an idle healthy stream).

use hobnix_core::live::events::Burst;
use hobnix_core::live::rules::clean;
use hobnix_core::system::{Followed, LineFollower};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How long a stream must live without error text to count as up.
const STABLE: f64 = 3.0;
/// The longest wait for a line, so that a stop is seen within it.
const RECEIVE_WAIT: f64 = 1.0;

/// What the handler of a stream does with what it follows.
pub(super) trait Lines {
    /// Whether the event line asks for a refresh (the handler may narrow what counts).
    fn accept(&mut self, line: &str) -> bool;
    /// One burst of accepted lines ended: ask for the refresh.
    fn flush(&mut self);
    /// The stream is up (said once for each connection).
    fn up(&mut self);
}

/// How a connection ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Ended {
    /// It printed an event, or lived on without error text.
    pub(super) up: bool,
    /// Why it ended: the last error text, else that the stream ended.
    pub(super) reason: String,
}

/// Follows `follower` until it ends or `stop` turns true. After a reconnect (`reconnected`) one full refresh is asked once the stream is
/// up: events in between were missed. Blocking.
pub(super) fn follow(
    follower: &mut dyn LineFollower,
    stop: &watch::Receiver<bool>,
    lines: &mut dyn Lines,
    reconnected: bool,
) -> Ended {
    let start = Instant::now();
    let seconds = |at: Instant| at.duration_since(start).as_secs_f64();
    let (mut up, mut burst, mut text) = (false, Burst::default(), String::new());
    while !*stop.borrow() {
        let now = seconds(Instant::now());
        let due = [burst.due(), (!up).then_some(STABLE)]
            .into_iter()
            .flatten()
            .reduce(f64::min);
        let wait = due.map_or(RECEIVE_WAIT, |due| (due - now).clamp(0.0, RECEIVE_WAIT));
        match follower.next_line(Duration::from_secs_f64(wait)) {
            Followed::Ended => break,
            Followed::Nothing => {
                let later = seconds(Instant::now());
                if !up && later >= STABLE && text.is_empty() {
                    up = true;
                    lines.up();
                    if reconnected {
                        burst.note(later);
                    }
                }
            }
            Followed::Line(line) if !line.trim_start().starts_with('{') => {
                let said = clean(line.trim());
                if !said.is_empty() {
                    text = said;
                }
            }
            Followed::Line(line) => {
                if lines.accept(&line) {
                    if !up {
                        up = true;
                        lines.up();
                    }
                    burst.note(seconds(Instant::now()));
                }
            }
        }
        if burst.ended(seconds(Instant::now())) {
            lines.flush();
            burst.clear();
        }
    }
    if burst.is_open() {
        lines.flush();
    }
    let reason = if text.is_empty() {
        "the stream ended".to_string()
    } else {
        text
    };
    Ended { up, reason }
}

#[cfg(test)]
mod tests;

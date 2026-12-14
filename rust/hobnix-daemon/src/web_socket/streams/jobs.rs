//! `_jobs_stream` of scripts/web-serve.py: the lines of a job as server-sent rows, from `hs sys jobs tail <unit> <next>` once a second, until
//! the job ended, the session is gone or the stream is old. The checks come in the order of Python: the session, the shape of the unit and
//! of `from`, the role of the read `jobs tail`, the number of streams.

use super::{Slot, Slots};
use crate::web_socket::auth::Signin;
use hobnix_core::api::socket::{AuthOutcome, JobLine, JobStreamRequest, StreamOpened};
use hobnix_core::system::Host;
use std::io;
use std::time::{Duration, Instant};

/// Seconds between two looks at the job (`HS_WEB_STREAM_EVERY`).
pub const EVERY: Duration = Duration::from_secs(1);

/// A stream ends after this long (`HS_WEB_STREAM_HOURS`, 6).
const MAX_AGE: Duration = Duration::from_hours(6);

/// Quiet rounds before a beat.
const BEAT_AFTER: u32 = 15;

/// Rounds that find the job unknown before the stream ends.
const GONE_AFTER: u32 = 4;

/// The longest unit name: `hs-` and 80 characters.
const UNIT_LIMIT: usize = 83;

/// True for `^hs-[A-Za-z0-9@._-]{1,80}$`.
fn is_unit(unit: &str) -> bool {
    unit.strip_prefix("hs-").is_some_and(|name| {
        (1..=UNIT_LIMIT - 3).contains(&name.len())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"@._-".contains(&byte))
    })
}

/// `[0-9]{1,7}`.
fn is_start(from: &str) -> bool {
    (1..=7).contains(&from.len()) && from.bytes().all(|byte| byte.is_ascii_digit())
}

/// An open job stream.
#[derive(Debug)]
pub struct OpenedJob {
    unit: String,
    next: u32,
    _slot: Slot,
}

/// Checks the request and takes a slot.
///
/// # Errors
/// The [`StreamOpened`] to answer with instead of `Open`.
pub(super) fn open_job(
    slots: &Slots,
    signin: &Signin,
    request: &JobStreamRequest,
) -> Result<OpenedJob, StreamOpened> {
    let principal = signin
        .authenticate(&request.credential, &request.client, false)
        .map_err(|refusal| StreamOpened::Refused { refusal })?;
    let from = if request.from.is_empty() {
        "0"
    } else {
        request.from.as_str()
    };
    if !is_unit(&request.unit) || !is_start(from) {
        return Err(StreamOpened::Unknown);
    }
    // the stream is the read `jobs tail`
    signin
        .allowed(&principal, &["jobs", "tail", &request.unit], false, &[])
        .map_err(|refusal: AuthOutcome| StreamOpened::Refused { refusal })?;
    let slot = slots.take().ok_or(StreamOpened::Full)?;
    Ok(OpenedJob {
        unit: request.unit.clone(),
        next: from.parse().unwrap_or(0),
        _slot: slot,
    })
}

/// What one look at the job says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Step {
    /// The line to write, if any.
    pub(crate) line: Option<JobLine>,
    /// The job is over, or gone.
    pub(crate) finished: bool,
}

/// The state between two looks.
#[derive(Debug)]
pub(crate) struct Tail {
    next: u32,
    gone: u32,
    quiet: u32,
    first: bool,
    last: Option<String>,
}

impl Tail {
    pub(crate) fn new(next: u32) -> Tail {
        Tail {
            next,
            gone: 0,
            quiet: 0,
            first: true,
            last: None,
        }
    }

    /// The `next` number the next look asks for.
    pub(crate) fn next(&self) -> u32 {
        self.next
    }

    /// One look: the exit code and output of `hs sys jobs tail`.
    pub(crate) fn step(&mut self, code: i32, out: &str) -> Step {
        let rows: Vec<Vec<String>> = out
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect();
        // the first row of that name that has a value, as the generators of web-serve.py read them
        let field = |name: &str| {
            rows.iter()
                .find(|row| row.len() > 1 && row.first().is_some_and(|first| first == name))
                .and_then(|row| row.get(1))
        };
        let state = if code != 0 && rows.is_empty() {
            self.gone += 1;
            "unknown".to_owned()
        } else {
            let state = field("state")
                .cloned()
                .unwrap_or_else(|| "unknown".to_owned());
            if let Some(next) = field("next").and_then(|text| text.parse().ok()) {
                self.next = next;
            }
            self.gone = if state == "unknown" { self.gone + 1 } else { 0 };
            state
        };
        let news = self.first
            || self.last.as_deref() != Some(state.as_str())
            || rows
                .iter()
                .any(|row| matches!(row.first().map(String::as_str), Some("line" | "exit")));
        let line = if news {
            self.quiet = 0;
            Some(JobLine::Rows { rows })
        } else {
            self.quiet += 1;
            self.quiet
                .is_multiple_of(BEAT_AFTER)
                .then_some(JobLine::Beat)
        };
        self.first = false;
        let finished = matches!(state.as_str(), "ok" | "failed")
            || (state == "unknown" && self.gone >= GONE_AFTER);
        self.last = Some(state);
        Step { line, finished }
    }
}

/// Follows the job until it ends, the session is gone or [`MAX_AGE`] is over, and writes the lines. Ends with [`JobLine::End`].
pub(super) fn run_job(
    opened: &OpenedJob,
    signin: &Signin,
    host: &Host,
    request: &JobStreamRequest,
    every: Duration,
    mut write: impl FnMut(&JobLine) -> io::Result<()>,
) {
    let mut tail = Tail::new(opened.next);
    let started = Instant::now();
    while started.elapsed() < MAX_AGE {
        // signed out, expired or locked: the stream ends like the polling would get a 401
        let Ok(principal) = signin.authenticate(&request.credential, &request.client, false) else {
            break;
        };
        let words = [
            "jobs".to_owned(),
            "tail".to_owned(),
            opened.unit.clone(),
            tail.next().to_string(),
        ];
        let (code, out) = host.scripts().sys_read(&words, &principal.actor());
        let step = tail.step(code, &out);
        if let Some(line) = step.line
            && write(&line).is_err()
        {
            return;
        }
        if step.finished {
            break;
        }
        std::thread::sleep(every);
    }
    // a failed write of the end is nobody's loss: the page reads the record
    let _written = write(&JobLine::End);
}

#[cfg(test)]
mod tests;

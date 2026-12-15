//! `NetmapSampler` and `_netmap_stream` of scripts/web-serve.py (docs/PLAN-network-map.md, part 2): the counters of the network map as
//! server-sent samples. ONE reading (`hs sys netmap counters`) per tick for all open pages: a thread runs only while at least one stream
//! is open (the first one starts it, the leave of the last one stops it), so a server nobody looks at is never sampled. A stream waits
//! for the next sample number and sends it; it never starts a process itself. Counters, not rates: the page divides two readings.

use crate::web_socket::auth::Signin;
use hobnix_core::api::socket::{NetmapLine, NetmapStreamRequest, StreamOpened};
use hobnix_core::system::Host;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Streams open at once (`HS_WEB_NETMAP_MAX`).
pub const MAX_NETMAP_STREAMS: usize = 4;

/// Seconds between two readings (`HS_WEB_NETMAP_EVERY`).
pub const EVERY: Duration = Duration::from_secs(2);

/// How long a stream waits for a sample before it says it is alive.
pub const BEAT: Duration = Duration::from_secs(5);

/// A stream ends after this long (`HS_WEB_STREAM_HOURS`, 6).
const MAX_AGE: Duration = Duration::from_hours(6);

/// The shortest rest between two readings.
const LEAST_REST: Duration = Duration::from_millis(200);

/// One reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sample {
    time: i64,
    rows: Vec<Vec<String>>,
}

#[derive(Debug, Default)]
struct State {
    users: usize,
    seq: u64,
    sample: Option<Sample>,
    running: bool,
}

#[derive(Debug)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shared sampler of the network map counters.
#[derive(Debug)]
pub struct Netmap {
    shared: Arc<Shared>,
    host: Arc<Host>,
    max: usize,
    every: Duration,
}

/// A place at the sampler; the sampler is told when it is dropped.
#[derive(Debug)]
pub struct Place {
    shared: Arc<Shared>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut state = held(&self.shared.state);
        state.users = state.users.saturating_sub(1);
        drop(state);
        self.shared.changed.notify_all();
    }
}

/// `t` and the rows of a reading, or None when the command failed (no old value is kept then). A row is a line with exactly two tabs.
fn reading(code: i32, out: &str, time: i64) -> Option<Sample> {
    if code != 0 {
        return None;
    }
    let rows = out
        .lines()
        .filter(|line| line.matches('\t').count() == 2)
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect();
    Some(Sample { time, rows })
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

impl Netmap {
    /// A sampler that reads through `host`, for at most `max` streams, one reading every `every`.
    pub fn new(host: Host, max: usize, every: Duration) -> Netmap {
        Netmap {
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                changed: Condvar::new(),
            }),
            host: Arc::new(host),
            max,
            every,
        }
    }

    /// A place for one more stream; None when `max` are open. The first one starts the sampler.
    pub fn join(&self) -> Option<Place> {
        let mut state = held(&self.shared.state);
        if state.users >= self.max {
            return None;
        }
        state.users += 1;
        if !state.running {
            state.running = true;
            let shared = Arc::clone(&self.shared);
            let host = Arc::clone(&self.host);
            let every = self.every;
            std::thread::spawn(move || sample_loop(&shared, &host, every));
        }
        Some(Place {
            shared: Arc::clone(&self.shared),
        })
    }

    /// The sample newer than `last`, waiting at most `timeout`; `(last, None)` when there is none.
    pub(super) fn wait(&self, last: u64, timeout: Duration) -> (u64, Option<Sample>) {
        let state = held(&self.shared.state);
        let (state, _timeout) = self
            .shared
            .changed
            .wait_timeout_while(state, timeout, |state| state.seq == last)
            .unwrap_or_else(PoisonError::into_inner);
        if state.seq == last {
            (last, None)
        } else {
            (state.seq, state.sample.clone())
        }
    }

    /// Whether the sampler thread runs.
    pub fn is_sampling(&self) -> bool {
        held(&self.shared.state).running
    }
}

fn sample_loop(shared: &Shared, host: &Host, every: Duration) {
    loop {
        {
            let mut state = held(&shared.state);
            if state.users == 0 {
                // nobody is looking: stop, and forget the old numbers
                state.running = false;
                state.sample = None;
                return;
            }
        }
        let started = Instant::now();
        let taken = {
            let (code, out) = host
                .scripts()
                .sys_read(&["netmap".to_owned(), "counters".to_owned()], "");
            reading(code, &out, now_millis())
        };
        {
            let mut state = held(&shared.state);
            state.seq += 1;
            state.sample = taken;
            drop(state);
            shared.changed.notify_all();
        }
        std::thread::sleep(every.saturating_sub(started.elapsed()).max(LEAST_REST));
    }
}

/// An open netmap stream.
#[derive(Debug)]
pub struct OpenedNetmap {
    _place: Place,
}

/// Checks the request and takes a place.
///
/// # Errors
/// The [`StreamOpened`] to answer with instead of `Open`.
pub(super) fn open_netmap(
    netmap: &Netmap,
    signin: &Signin,
    request: &NetmapStreamRequest,
) -> Result<OpenedNetmap, StreamOpened> {
    let principal = signin
        .authenticate(&request.credential, &request.client, false)
        .map_err(|refusal| StreamOpened::Refused { refusal })?;
    signin
        .allowed(&principal, &["netmap", "counters"], false, &[])
        .map_err(|refusal| StreamOpened::Refused { refusal })?;
    let place = netmap.join().ok_or(StreamOpened::Full)?;
    Ok(OpenedNetmap { _place: place })
}

/// Writes a sample as it comes and a beat after `beat` of silence, until a write fails, the session is gone or [`MAX_AGE`] is over; ends
/// with [`NetmapLine::End`] when the time is over.
pub(super) fn run_netmap(
    netmap: &Netmap,
    _opened: &OpenedNetmap,
    signin: &Signin,
    request: &NetmapStreamRequest,
    beat: Duration,
    mut write: impl FnMut(&NetmapLine) -> io::Result<()>,
) {
    let started = Instant::now();
    let mut seq = u64::MAX;
    while started.elapsed() < MAX_AGE {
        // signed out, expired or locked: the stream ends like the polling would get a 401
        if signin
            .authenticate(&request.credential, &request.client, false)
            .is_err()
        {
            return;
        }
        let (next, sample) = netmap.wait(seq, beat);
        seq = next;
        let line = match sample {
            Some(Sample { time, rows }) => NetmapLine::Sample { time, rows },
            None => NetmapLine::Beat,
        };
        if write(&line).is_err() {
            return;
        }
    }
    // a failed write of the end is nobody's loss
    let _written = write(&NetmapLine::End);
}

#[cfg(test)]
mod tests;

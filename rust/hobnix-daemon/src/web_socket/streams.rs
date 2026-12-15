//! The follow streams of the web socket (#1432, ADR 0037 rule 19 for the limits): a job (`hs sys jobs tail`), later a log and the network
//! map. Each is a connection that stays open and gets one line per item until the page, hobnix-web or the session is gone, as `events` does.
//! A stream takes one slot of its kind; the slot goes back when the stream ends.

mod jobs;
mod logs;
mod netmap;

pub use jobs::{EVERY, OpenedJob};
pub use logs::{OpenedLog, TICK};
pub use netmap::{BEAT, EVERY as NETMAP_EVERY, MAX_NETMAP_STREAMS, Netmap, OpenedNetmap};

use crate::web_socket::auth::Signin;
use hobnix_core::api::socket::{
    JobLine, JobStreamRequest, LogLine, LogStreamRequest, NetmapLine, NetmapStreamRequest,
    StreamOpened,
};
use hobnix_core::system::Host;
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Streams of one kind open at once (`HS_WEB_STREAM_MAX` of web-serve.py, 6 for jobs).
pub const MAX_JOB_STREAMS: usize = 6;

/// The job streams of the daemon: their slots and the scripts they read with.
#[derive(Debug)]
pub struct JobStreams {
    slots: Slots,
    host: Host,
}

impl JobStreams {
    /// Job streams that read through `host`.
    pub fn new(host: Host) -> JobStreams {
        JobStreams {
            slots: Slots::new(MAX_JOB_STREAMS),
            host,
        }
    }

    /// Checks the request and takes a slot.
    ///
    /// # Errors
    /// The [`StreamOpened`] to answer with instead of `Open`.
    pub fn open(
        &self,
        signin: &Signin,
        request: &JobStreamRequest,
    ) -> Result<OpenedJob, StreamOpened> {
        jobs::open_job(&self.slots, signin, request)
    }

    /// Follows the job and writes its lines until it ends.
    pub fn run(
        &self,
        opened: &OpenedJob,
        signin: &Signin,
        request: &JobStreamRequest,
        every: Duration,
        write: impl FnMut(&JobLine) -> io::Result<()>,
    ) {
        jobs::run_job(opened, signin, &self.host, request, every, write);
    }

    /// How many job streams are open.
    pub fn open_count(&self) -> usize {
        self.slots.taken()
    }
}

/// The network map streams of the daemon: the shared sampler.
#[derive(Debug)]
pub struct NetmapStreams {
    netmap: Netmap,
}

impl NetmapStreams {
    /// Network map streams that read through `host`.
    pub fn new(host: Host) -> NetmapStreams {
        NetmapStreams {
            netmap: Netmap::new(host, MAX_NETMAP_STREAMS, NETMAP_EVERY),
        }
    }

    /// Checks the request and takes a place at the sampler.
    ///
    /// # Errors
    /// The [`StreamOpened`] to answer with instead of `Open`.
    pub fn open(
        &self,
        signin: &Signin,
        request: &NetmapStreamRequest,
    ) -> Result<OpenedNetmap, StreamOpened> {
        netmap::open_netmap(&self.netmap, signin, request)
    }

    /// Writes the samples until the session is gone, a write fails or the stream is old.
    pub fn run(
        &self,
        opened: &OpenedNetmap,
        signin: &Signin,
        request: &NetmapStreamRequest,
        write: impl FnMut(&NetmapLine) -> io::Result<()>,
    ) {
        netmap::run_netmap(&self.netmap, opened, signin, request, BEAT, write);
    }

    /// Whether the sampler runs.
    pub fn is_sampling(&self) -> bool {
        self.netmap.is_sampling()
    }
}

/// Log streams open at once, and per user (`HS_WEB_LOGS_MAX` 8, `HS_WEB_LOGS_USER_MAX` 4).
const MAX_LOG_STREAMS: usize = 8;
const MAX_LOG_STREAMS_PER_USER: usize = 4;

/// The log streams of the daemon: a cap in all and one per user, and the scripts they read with.
#[derive(Debug)]
pub struct LogStreams {
    slots: UserSlots,
    host: Host,
}

impl LogStreams {
    /// Log streams that follow through `host`.
    pub fn new(host: Host) -> LogStreams {
        LogStreams {
            slots: UserSlots::new(MAX_LOG_STREAMS, MAX_LOG_STREAMS_PER_USER),
            host,
        }
    }

    /// Checks the request, takes a slot and starts the program.
    ///
    /// # Errors
    /// The [`StreamOpened`] to answer with instead of `Open`.
    pub fn open(
        &self,
        signin: &Signin,
        request: &LogStreamRequest,
    ) -> Result<OpenedLog, StreamOpened> {
        logs::open_log(&self.slots, signin, &self.host, request)
    }

    /// Writes the lines of the log until it ends, the session is gone or the stream is old.
    pub fn run(
        &self,
        opened: OpenedLog,
        signin: &Signin,
        request: &LogStreamRequest,
        tick: Duration,
        write: impl FnMut(&LogLine) -> io::Result<()>,
    ) {
        logs::run_log(opened, signin, request, tick, write);
    }

    /// How many log streams are open.
    pub fn open_count(&self) -> usize {
        self.slots.total()
    }
}

/// How many streams may be open in all and per user.
#[derive(Debug, Clone)]
pub struct UserSlots {
    state: Arc<Mutex<HashMap<String, usize>>>,
    max: usize,
    max_per_user: usize,
}

/// A slot of a user; it goes back when this is dropped.
#[derive(Debug)]
pub struct UserSlot {
    state: Arc<Mutex<HashMap<String, usize>>>,
    user: String,
}

impl UserSlots {
    /// `max` streams in all, `max_per_user` of one user.
    pub fn new(max: usize, max_per_user: usize) -> UserSlots {
        UserSlots {
            state: Arc::new(Mutex::new(HashMap::new())),
            max,
            max_per_user,
        }
    }

    /// Takes a slot for `user`; None when the caps are reached.
    pub fn take(&self, user: &str) -> Option<UserSlot> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let all: usize = state.values().sum();
        let mine = state.get(user).copied().unwrap_or(0);
        if all >= self.max || mine >= self.max_per_user {
            return None;
        }
        state.insert(user.to_owned(), mine + 1);
        Some(UserSlot {
            state: Arc::clone(&self.state),
            user: user.to_owned(),
        })
    }

    /// How many are taken in all.
    pub fn total(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .sum()
    }
}

impl Drop for UserSlot {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = state.get_mut(&self.user) {
            *open = open.saturating_sub(1);
            if *open == 0 {
                state.remove(&self.user);
            }
        }
    }
}

/// How many streams of one kind may be open.
#[derive(Debug, Clone)]
pub struct Slots {
    open: Arc<AtomicUsize>,
    max: usize,
}

/// A slot that is taken; it is given back when this is dropped.
#[derive(Debug)]
pub struct Slot {
    open: Arc<AtomicUsize>,
}

impl Slots {
    /// Room for `max` streams.
    pub fn new(max: usize) -> Slots {
        Slots {
            open: Arc::new(AtomicUsize::new(0)),
            max,
        }
    }

    /// Takes a slot; None when `max` are taken.
    pub fn take(&self) -> Option<Slot> {
        let taken = self
            .open
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |open| {
                (open < self.max).then_some(open + 1)
            });
        taken.is_ok().then(|| Slot {
            open: Arc::clone(&self.open),
        })
    }

    /// How many are taken now.
    pub fn taken(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_has_four_of_the_eight_log_slots() {
        let slots = UserSlots::new(8, 4);
        let anna: Vec<UserSlot> = (0..4).map(|_| slots.take("anna").expect("mine")).collect();
        assert!(slots.take("anna").is_none());
        let ben: Vec<UserSlot> = (0..4).map(|_| slots.take("ben").expect("his")).collect();
        assert!(slots.take("cleo").is_none(), "eight are open in all");
        assert_eq!(slots.total(), 8);
        drop(anna);
        assert!(slots.take("cleo").is_some());
        drop(ben);
    }

    #[test]
    fn a_slot_goes_back_when_it_is_dropped_and_no_more_than_max_are_given() {
        let slots = Slots::new(2);
        let first = slots.take().expect("one");
        let second = slots.take().expect("two");
        assert!(slots.take().is_none());
        assert_eq!(slots.taken(), 2);
        drop(first);
        assert_eq!(slots.taken(), 1);
        let third = slots.take().expect("room again");
        assert!(slots.take().is_none());
        drop((second, third));
        assert_eq!(slots.taken(), 0);
    }
}

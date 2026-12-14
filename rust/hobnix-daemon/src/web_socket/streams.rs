//! The follow streams of the web socket (#1432, ADR 0037 rule 19 for the limits): a job (`hs sys jobs tail`), later a log and the network
//! map. Each is a connection that stays open and gets one line per item until the page, hobnix-web or the session is gone, as `events` does.
//! A stream takes one slot of its kind; the slot goes back when the stream ends.

mod jobs;

pub use jobs::{EVERY, OpenedJob};

use crate::web_socket::auth::Signin;
use hobnix_core::api::socket::{JobLine, JobStreamRequest, StreamOpened};
use hobnix_core::system::Host;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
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

//! The runner's test event log: each event sent is one line `event <kind> <text> <payload>` (`-` for none), in a log the fake book
//! may share, so a test sees the order of record writes and events; it fails every send when asked to.

use super::fake::{Log, lines};
use super::{JobEvent, JobEvents, Signals, Tell};
use crate::{Error, Result};

/// Records each event, or fails each send when `fail` is set.
#[derive(Debug, Default, Clone)]
pub(super) struct FakeEvents {
    pub(super) log: Log,
    pub(super) fail: bool,
}

impl FakeEvents {
    /// The lines of the log so far.
    pub(super) fn sent(&self) -> Vec<String> {
        lines(&self.log)
    }

    /// A [`Tell`] of `signals` and these events.
    pub(super) fn with<'a>(&'a self, signals: &'a dyn Signals) -> Tell<'a> {
        Tell {
            signals,
            events: self,
        }
    }
}

/// Events a test does not look at: each send is taken and forgotten.
#[derive(Debug, Clone, Copy)]
pub(super) struct NoEvents;

impl NoEvents {
    /// A [`Tell`] of `signals` and no events to look at.
    pub(super) fn with(signals: &dyn Signals) -> Tell<'_> {
        Tell {
            signals,
            events: &NoEvents,
        }
    }
}

impl JobEvents for NoEvents {
    fn send(&self, _event: &JobEvent) -> Result<()> {
        Ok(())
    }
}

impl JobEvents for FakeEvents {
    fn send(&self, event: &JobEvent) -> Result<()> {
        if self.fail {
            return Err(Error::failed(format!("{} not written", event.kind)));
        }
        let payload = event.payload.as_deref().unwrap_or("-");
        self.log
            .lock()
            .expect("the log")
            .push(format!("event {} {} {payload}", event.kind, event.text));
        Ok(())
    }
}

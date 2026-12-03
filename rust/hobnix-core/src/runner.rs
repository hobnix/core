//! The job runner's logic (ADR 0036 OP9 to OP12, ADR 0038): one queued job runs once; the facts are read again before apply; a
//! cancel request is honoured by class; the record gets one end; then the refresh signals go out. No system call is made here: the
//! store is a [`JobBook`], the live state a [`Signals`], the machine a `Host`.

mod cancel;
mod context;
#[cfg(test)]
mod fake;
mod interrupt;
mod run;
mod signals;
#[cfg(test)]
mod tests;

pub use cancel::{CancelVerdict, verdict};
pub use interrupt::after_interrupt_line;
pub use run::{Ended, run_change};
pub use signals::refresh_resources;

use crate::ops::{CancelClass, Resource};
use crate::{Error, Result};

/// How a job ended.
#[derive(Debug)]
pub enum Outcome {
    /// Apply returned well.
    Done,
    /// Plan or apply failed; the error says why.
    Failed(Error),
    /// A cancel request ended it at a step or safe point.
    Cancelled,
    /// The facts differ from the plan: nothing was changed (OP10).
    Refused(Error),
}

/// The job store as the runner sees it (JR1): today's record files now, the database later (#1340).
pub trait JobBook {
    /// Change: the queued job begins. Refused when it is not queued: a job runs once (OP12).
    ///
    /// # Errors
    ///
    /// When the job is not queued, or the record cannot be written.
    fn begin(&self, job: &str) -> Result<()>;

    /// Change: the job is at step `number` of `of`, of class `cancel`. The class is kept so that a stop request (JR18) and an update
    /// (JR19) know whether the running step may be cut off.
    ///
    /// # Errors
    ///
    /// When the record cannot be written.
    fn step(&self, job: &str, number: u32, of: u32, cancel: CancelClass, text: &str) -> Result<()>;

    /// Read: whether somebody asked the job to stop (JR18: a request, the state stays).
    ///
    /// # Errors
    ///
    /// When the record cannot be read.
    fn cancel_requested(&self, job: &str) -> Result<bool>;

    /// Change: how the job ended.
    ///
    /// # Errors
    ///
    /// When the record cannot be written.
    fn end(&self, job: &str, outcome: &Outcome) -> Result<()>;
}

/// Where "read this again" goes (PLAN-core-daemon section 7): never a value, may come twice.
pub trait Signals {
    /// Change: ask for these resources to be read again.
    ///
    /// # Errors
    ///
    /// When the signal cannot be sent.
    fn refresh(&self, resources: &[Resource]) -> Result<()>;
}

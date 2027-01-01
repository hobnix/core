//! The job runner's logic (ADR 0036 OP9 to OP12, ADR 0038): one queued job runs once; the facts are read again before apply; a
//! cancel request is honoured by class; the record gets one end; then the refresh signals go out. No system call is made here: the
//! store is a [`JobBook`], the live state a [`Signals`], the machine a `Host`.
//!
//! A core job is started by [`start_change`] (a unit `hs-job-<id>` that runs `hobnix job run <id>`) and run inside that unit by
//! [`run_stored`]. [`StoreBook`] and [`LiveSignals`] are the real book and signals.

mod cancel;
mod context;
mod credentials;
mod events;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod fake_desk;
#[cfg(test)]
mod fake_events;
#[cfg(test)]
mod fake_locker;
mod inline;
mod interrupt;
mod live;
mod locker;
mod lockset;
mod run;
mod signals;
mod start;
mod stop;
mod store_book;
mod table;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_credentials;
#[cfg(test)]
mod tests_cut_off;
#[cfg(test)]
mod tests_events;
#[cfg(test)]
mod tests_inline;
#[cfg(test)]
mod tests_locks;
#[cfg(test)]
mod tests_packaged;
#[cfg(test)]
mod tests_push;
#[cfg(test)]
mod tests_start;
#[cfg(test)]
mod tests_stop;
#[cfg(test)]
mod tests_unsafe;
mod unsafe_jobs;

pub use cancel::{CancelVerdict, verdict};
pub(crate) use context::Context;
pub use credentials::Credentials;
pub use events::{JobEvent, JobEvents, LogEvents};
pub use inline::run_inline;
pub use interrupt::after_interrupt_line;
pub use live::LiveSignals;
pub use locker::{KernelLocker, Locking, TIMER_WAIT, wait_for};
pub use lockset::lock_set;
pub use run::{Ended, RunWith, Tell, run_change};
pub(crate) use run::{Task, drive};
pub use signals::refresh_resources;
pub use start::{Origin, Started, start_change};
pub(crate) use start::{Submission, submit, target_of};
pub use stop::{Stopping, stop_job};
pub use store_book::StoreBook;
pub use table::{declared_cancel, run_as, run_job, run_stored};
pub use unsafe_jobs::{UnsafeJob, unsafe_jobs};

use crate::jobs::{Claimed, Details, NewJob};
use crate::locks::{Label, LockSet, Wait};
use crate::ops::{CancelClass, Resource};
use crate::system::UnitName;
use crate::{Error, Result};
use std::fmt;

/// How a job ended.
#[derive(Debug)]
pub enum Outcome {
    /// Apply returned well.
    Done,
    /// Plan or apply failed; the error says why.
    Failed(Error),
    /// A cancel request ended it at a step or safe point.
    Cancelled,
    /// The facts differ from the plan, or a lock it needs is held (N3): nothing was changed (OP10).
    Refused(Error),
    /// A timer job found a pool change running (owner answer 3): nothing was changed, and that is no error. The text says why.
    Skipped(String),
}

/// The kernel locks of a job's targets (ADR 0038 JR6 to JR11), as the runner sees them: the real [`KernelLocker`] or a test's fake.
pub trait Locker {
    /// Change: takes every lock of `set` for the holder `label`, or none, waiting as `wait` says.
    ///
    /// # Errors
    ///
    /// As [`crate::locks::take`]: `Refused` whose source is a [`crate::locks::Busy`] or a [`crate::locks::PoolChange`], `Failed`
    /// when a lock file cannot be used.
    fn take(&self, set: &LockSet, label: &Label, wait: Wait) -> Result<Box<dyn Release>>;
}

/// Locks a job holds; dropping them gives them back.
pub trait Release: fmt::Debug {
    /// A second descriptor of the lock over all instances, when it is held exclusive: for a script the job runs, which then
    /// does not take it itself.
    fn instances_lock(&self) -> Option<std::fs::File> {
        None
    }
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

    /// Change: how the job ended. Returns the state the record ended in, which its `job.*` event follows: a failed job with a stop
    /// request ends `cancelled`, as lib/job.sh's `finish` does.
    ///
    /// # Errors
    ///
    /// When the record cannot be written or read back.
    fn end(&self, job: &str, outcome: &Outcome) -> Result<String>;
}

/// The job store as a start sees it (JR4, JR5): a job is claimed with its details, then gets its unit, or ends before it ran.
pub trait JobDesk {
    /// Read: the job the request id of `details` started already, with the same operation and input (JR5); None for details without
    /// a request id or one that started nothing yet.
    ///
    /// # Errors
    ///
    /// As [`JobDesk::claim`]: `Refused` for a request id that started another request; `Failed` when the store cannot be read.
    fn existing(&self, details: &Details) -> Result<Option<String>>;

    /// Change: a queued record with these details, or the job this request id started already.
    ///
    /// # Errors
    ///
    /// `Refused` for a request id that started another request; `Failed` when the record or the details cannot be written.
    fn claim(&self, job: &NewJob<'_>, details: &Details) -> Result<Claimed>;

    /// Change: the job runs in this unit.
    ///
    /// # Errors
    ///
    /// When the record cannot be written.
    fn set_unit(&self, job: &str, unit: &UnitName) -> Result<()>;

    /// Change: the job ends `failed` before it ran, because of `error` (JR20: its unit was not started).
    ///
    /// # Errors
    ///
    /// When the record cannot be written.
    fn end_unstarted(&self, job: &str, error: &Error) -> Result<()>;

    /// Change: ends a claimed job whose start was cut off (step 8); true when it ended it. `unit_alive` says whether the job's unit
    /// runs: a job whose unit runs is never ended.
    ///
    /// # Errors
    ///
    /// When the record cannot be read or written.
    fn end_if_cut_off(&self, job: &str, unit_alive: bool) -> Result<bool>;

    /// Read: the queued core jobs claimed more than [`crate::jobs::START_GRACE_SECONDS`] ago (step 8). Each may be a start that was
    /// cut off, also one no retry finds: cut off before its details were saved, or started without a request id.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    fn overdue_starts(&self) -> Result<Vec<String>>;
}

/// The job store as a stop request sees it (JR18): the class of the running step, the request, and the end once the unit is gone.
pub trait StopBook {
    /// Read: the operation of the core job `job`, the class word of its running step (None before the first step) and its unit;
    /// None for a job that is no core job or has ended.
    ///
    /// # Errors
    ///
    /// When the record or the details cannot be read.
    fn class(&self, job: &str) -> Result<Option<(String, Option<String>, UnitName)>>;

    /// Read: the ids of the core jobs in the store, ended ones too, sorted (an update looks for the running ones, JR19).
    ///
    /// # Errors
    ///
    /// When the store cannot be read: a job not seen might be one that must not be cut off.
    fn core_jobs(&self) -> Result<Vec<String>>;

    /// Change: `by` asked the job to stop; `safe` says whether it stops at a safe point. The state stays.
    ///
    /// # Errors
    ///
    /// When the job has ended, or the record cannot be written.
    fn request(&self, job: &str, by: &str, safe: bool) -> Result<()>;

    /// Change: the request is taken back (the unit did not stop).
    ///
    /// # Errors
    ///
    /// When the record cannot be written.
    fn withdraw(&self, job: &str) -> Result<()>;

    /// Change: the unit is gone, so the job ends `cancelled`; true when this ended it.
    ///
    /// # Errors
    ///
    /// When the record cannot be written.
    fn stopped(&self, job: &str) -> Result<bool>;
}

/// Where a run tells others it ended: "read this again" (PLAN-core-daemon section 7, never a value, may come twice) and the success
/// push of a long job (JR23).
pub trait Signals {
    /// Change: ask for these resources to be read again.
    ///
    /// # Errors
    ///
    /// When the signal cannot be sent.
    fn refresh(&self, resources: &[Resource]) -> Result<()>;

    /// Change: tell the person that the long job `description` ended well (ADR 0038 JR23); sent at most once per run.
    ///
    /// # Errors
    ///
    /// When the push cannot be sent.
    fn pushed_done(&self, description: &str) -> Result<()>;
}

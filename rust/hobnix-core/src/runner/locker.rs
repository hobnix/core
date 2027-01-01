//! The real locker: the kernel locks of [`crate::locks`], whose holders are named through the host's kernel; and how long a job
//! waits for them (owner answers 1 and 3 of #1339).

use super::{Locker, Release};
use crate::Result;
use crate::locks::{self, Held, Label, LockPaths, LockSet, Wait};
use crate::system::Host;
use std::fmt;
use std::fs::File;
use std::time::Duration;

/// How long a timer job waits for a lock that is taken, as `bulk_lock_job` does.
pub const TIMER_WAIT: Duration = Duration::from_mins(30);

/// The wait of a job started by `source` (the record's `source`): a timer waits [`TIMER_WAIT`] and skips while a pool change runs;
/// a person, and everything else, is refused at once (N3, N8).
pub fn wait_for(source: Option<&str>) -> Wait {
    if source == Some("timer") {
        Wait::Timer(TIMER_WAIT)
    } else {
        Wait::No
    }
}

/// The lock files under `paths`; a refusal names the holder as the kernel of `host` says.
#[derive(Debug)]
pub struct KernelLocker<'a> {
    /// Where the lock files are.
    pub paths: LockPaths,
    /// Whose kernel tells whether a labelled holder still holds its lock.
    pub host: &'a Host,
}

impl Release for Held {
    fn instances_lock(&self) -> Option<File> {
        self.all_instances()
    }
}

impl Locker for KernelLocker<'_> {
    fn take(&self, set: &LockSet, label: &Label, wait: Wait) -> Result<Box<dyn Release>> {
        let held = locks::take(&self.paths, set, label, wait, self.host.kernel())?;
        Ok(Box::new(held))
    }
}

/// How a run takes the locks of its job: with this locker, waiting as `wait` says.
#[derive(Clone, Copy)]
pub struct Locking<'a> {
    /// Who takes them.
    pub locker: &'a dyn Locker,
    /// How long a taken lock is waited for.
    pub wait: Wait,
}

/// The wait only.
impl fmt::Debug for Locking<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Locking")
            .field("wait", &self.wait)
            .finish_non_exhaustive()
    }
}

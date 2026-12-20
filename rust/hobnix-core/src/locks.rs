//! The kernel locks a core job holds (ADR 0038 JR6 to JR11): the same files and the same `flock` modes as
//! `scripts/lib/bulklock.sh` and `scripts/lib/ilock.sh`, so a shell command and a core job exclude each other. The lock files are the
//! core's own files under `/run` (SA1); only the check whether a process still holds a lock reads the kernel, through `Kernel`.
//!
//! The storage lock also gets a holder note, `/run/hs-bulk.lock.holder`, in the format of the instance labels (JR13).

mod key;
mod label;
mod take;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_config;

pub use key::{ConfigFile, InstanceName, LockKey, LockSet, Mode};
pub use label::{Busy, Label};
pub use take::{Held, PoolChange, take};

use std::path::PathBuf;
use std::time::Duration;

/// Where the lock files are (knobs `HS_LOCK`, `HS_LOCK_ADMIN`, `HS_ILOCK_DIR`, read in `Config` only, SA3).
#[derive(Debug, Clone)]
pub struct LockPaths {
    /// The storage lock (`/run/hs-bulk.lock`).
    pub storage: PathBuf,
    /// The marker of a running pool change (`/run/hs-bulk.admin`).
    pub storage_admin: PathBuf,
    /// The folder of the instance locks (`/run/hs/lock`).
    pub dir: PathBuf,
}

/// How long [`take`] tries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// One try.
    No,
    /// Again every second until this is over, holding nothing between the tries.
    UpTo(Duration),
    /// As a timer job waits (owner answer 3, `bulk_lock_job`): as `UpTo`, but after each busy try it looks for the marker of a pool
    /// change (`storage_admin`). While one runs, the job skips this time: a pool change that starts during the wait counts too.
    Timer(Duration),
}

//! Taking a set of locks, all of them or none (JR10), and giving them back.

use super::label::{self, Busy, Label};
use super::{LockKey, LockPaths, LockSet, Wait};
use crate::system::Kernel;
use crate::{Error, Result};
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// The pause between two tries, as the loop of ilock.sh.
const RETRY: Duration = Duration::from_secs(1);
/// ilock.sh opens its files with umask 077.
const INSTANCE_FILE_MODE: u32 = 0o600;
/// bulklock.sh opens its file with the usual umask (owner answer 5); an existing file keeps its mode.
const STORAGE_FILE_MODE: u32 = 0o644;

/// One lock this process holds: the open file is the lock.
struct HeldLock {
    path: PathBuf,
    is_exclusive: bool,
    is_labelled: bool,
    file: File,
}

impl HeldLock {
    /// The label goes while the lock is still held; closing the file frees the lock.
    fn release(self) {
        if self.is_labelled {
            label::remove_own_label(&self.path);
        }
        drop(self.file);
    }
}

/// The locks of one job; dropping it releases them, newest first, own labels removed before each file is closed.
#[derive(Default)]
pub struct Held {
    locks: Vec<HeldLock>,
}

/// The paths only.
impl fmt::Debug for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Held")
            .field(
                "locks",
                &self.locks.iter().map(|lock| &lock.path).collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl Held {
    /// A second descriptor of the held exclusive lock over all instances, for a program that keeps it while this process does.
    pub fn all_instances(&self) -> Option<File> {
        let all = self.locks.iter().find(|lock| {
            lock.is_exclusive && lock.path.file_name() == Some("instance-all".as_ref())
        })?;
        all.file.try_clone().ok()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        while let Some(lock) = self.locks.pop() {
            lock.release();
        }
    }
}

/// Why a timer job skips: a pool change runs (`/run/hs-bulk.admin` is there) while a lock it needs is taken (`bulk_lock_job`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolChange;

impl fmt::Display for PoolChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("A pool change (hs pool bulk) is running: nothing is changed this time.")
    }
}

impl std::error::Error for PoolChange {}

/// Takes every lock of `set`, in its order, or none. With [`Wait::UpTo`] or [`Wait::Timer`] it tries again every second, holding
/// nothing in between. Each exclusive lock gets a label for `label`.
///
/// # Errors
/// `Refused` with the text of the shell when a lock stays taken; its source is the [`Busy`]. With [`Wait::Timer`], `Refused` whose
/// source is [`PoolChange`] as soon as a lock is taken while a pool change runs. `Failed` when the folder of the instance locks
/// cannot be made, or a lock file cannot be opened or locked.
pub fn take(
    paths: &LockPaths,
    set: &LockSet,
    label: &Label,
    wait: Wait,
    kernel: &dyn Kernel,
) -> Result<Held> {
    if set.keys().is_empty() {
        return Ok(Held::default());
    }
    if set.keys().iter().any(LockKey::is_instance_lock) {
        make_dirs(&paths.dir)?;
    }
    let limit = match wait {
        Wait::No => Duration::ZERO,
        Wait::UpTo(limit) | Wait::Timer(limit) => limit,
    };
    let start = Instant::now();
    loop {
        let busy_key = match attempt(paths, set)? {
            Ok(held) => return Ok(labelled(held, label)),
            Err(key) => key,
        };
        // checked on every round, so that a pool change that starts while the timer job waits makes it skip
        if matches!(wait, Wait::Timer(_)) && paths.storage_admin.exists() {
            return Err(Error::refused(PoolChange.to_string()).because(PoolChange));
        }
        let left = limit.saturating_sub(start.elapsed());
        if left.is_zero() {
            let busy = Busy::of(busy_key, paths, kernel);
            return Err(Error::refused(busy.to_string()).because(busy));
        }
        thread::sleep(left.min(RETRY));
    }
}

/// One try: everything taken, or the first busy key with nothing kept.
fn attempt(paths: &LockPaths, set: &LockSet) -> Result<std::result::Result<Held, LockKey>> {
    let mut held = Held::default();
    for key in set.keys() {
        let path = key.file(paths);
        let file = open(&path, key)?;
        let is_exclusive = key.is_exclusive();
        let taken = if is_exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        };
        match taken {
            Ok(()) => held.locks.push(HeldLock {
                path,
                is_exclusive,
                is_labelled: false,
                file,
            }),
            // `held` is dropped here: what this try took goes back, newest first
            Err(TryLockError::WouldBlock) => return Ok(Err(key.clone())),
            Err(TryLockError::Error(error)) => return Err(cannot_open(&path).because(error)),
        }
    }
    Ok(Ok(held))
}

fn open(path: &Path, key: &LockKey) -> Result<File> {
    let mode = match key {
        LockKey::Storage => STORAGE_FILE_MODE,
        LockKey::AllInstances(_)
        | LockKey::Instance(_)
        | LockKey::Config(_)
        | LockKey::Packages => INSTANCE_FILE_MODE,
    };
    OpenOptions::new()
        .append(true)
        .create(true)
        .mode(mode)
        .open(path)
        .map_err(|error| cannot_open(path).because(error))
}

fn cannot_open(path: &Path) -> Error {
    Error::failed(format!(
        "The lock file {} cannot be opened.",
        path.display()
    ))
}

/// Labels the exclusive locks; the order of `set` is the order of `held`.
fn labelled(mut held: Held, label: &Label) -> Held {
    for lock in held.locks.iter_mut().filter(|lock| lock.is_exclusive) {
        label::write_label(&lock.path, label);
        lock.is_labelled = true;
    }
    held
}

/// As `ilock_make_dirs`: the parent readable by others, the lock folder and its `instance` folder for root alone.
fn make_dirs(dir: &Path) -> Result<()> {
    let instances = dir.join("instance");
    if instances.is_dir() {
        return Ok(());
    }
    let parent = dir.parent().unwrap_or(dir);
    DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(parent)
        .and_then(|()| {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&instances)
        })
        .and_then(|()| fs::set_permissions(dir, Permissions::from_mode(0o700)))
        .and_then(|()| fs::set_permissions(&instances, Permissions::from_mode(0o700)))
        .map_err(|error| {
            Error::failed(format!(
                "The folder of the instance locks ({}) cannot be made.",
                dir.display()
            ))
            .because(error)
        })
}

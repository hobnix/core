//! A fake locker for the runner's tests: it writes `lock <keys>` and `unlock <keys>` into a log, and refuses keys another holder
//! has, as the real one does.

use super::fake::Log;
use super::fake_events::FakeEvents;
use super::{Credentials, Ended, JobBook, Locker, Locking, Release, RunWith, Signals, Tell};
use crate::locks::{Busy, Held, Label, LockKey, LockSet, Mode, PoolChange, Wait};
use crate::ops::{Change, Plan};
use crate::system::Host;
use crate::{Error, Result};
use std::sync::Arc;

/// A locker whose locks are free unless `busy` names them.
#[derive(Debug, Default)]
pub(super) struct FakeLocker {
    pub(super) log: Log,
    /// The keys another holder has.
    pub(super) busy: Vec<LockKey>,
    /// A pool change runs: a timer's take of a busy key skips.
    pub(super) pool_change: bool,
}

/// The name of a key in the log.
fn word(key: &LockKey) -> String {
    match key {
        LockKey::Storage => "storage".to_string(),
        LockKey::AllInstances(Mode::Shared) => "instance-all:shared".to_string(),
        LockKey::AllInstances(Mode::Exclusive) => "instance-all".to_string(),
        LockKey::Instance(name) => format!("instance/{name}"),
        LockKey::Config(file) => format!("config/{}", file.name()),
        LockKey::Packages => "packages".to_string(),
    }
}

fn words(set: &LockSet) -> String {
    let words: Vec<String> = set.keys().iter().map(word).collect();
    words.join(" ")
}

/// Fake locks: dropping them writes `unlock <keys>`.
#[derive(Debug)]
struct FakeHeld {
    log: Log,
    keys: String,
}

impl Release for FakeHeld {}

impl Drop for FakeHeld {
    fn drop(&mut self) {
        let line = format!("unlock {}", self.keys);
        self.log.lock().expect("the log").push(line);
    }
}

impl Locker for FakeLocker {
    fn take(&self, set: &LockSet, _label: &Label, wait: Wait) -> Result<Box<dyn Release>> {
        if set.keys().is_empty() {
            // as the real one: nothing to take, nothing to write
            return Ok(Box::new(Held::default()));
        }
        if let Some(key) = set.keys().iter().find(|key| self.busy.contains(key)) {
            if self.pool_change && matches!(wait, Wait::Timer(_)) {
                return Err(Error::refused(PoolChange.to_string()).because(PoolChange));
            }
            let busy = Busy {
                key: key.clone(),
                holder: None,
            };
            return Err(Error::refused(busy.to_string()).because(busy));
        }
        let keys = words(set);
        let line = format!("lock {keys}");
        self.log.lock().expect("the log").push(line);
        Ok(Box::new(FakeHeld {
            log: Arc::clone(&self.log),
            keys,
        }))
    }
}

/// Runs the job `job-1` of `C`, which gets no password, with `locker` and `wait`.
pub(super) fn run_with<C: Change>(
    input: &C::Input,
    plan: &Plan<C::Facts>,
    host: &Host,
    (book, signals): (&dyn JobBook, &dyn Signals),
    locker: &dyn Locker,
    wait: Wait,
) -> Result<Ended> {
    let events = FakeEvents::default();
    run_told::<C>(
        input,
        plan,
        host,
        (book, events.with(signals)),
        locker,
        wait,
    )
}

/// [`run_with`], whose events go to the fake of `tell`.
pub(super) fn run_told<C: Change>(
    input: &C::Input,
    plan: &Plan<C::Facts>,
    host: &Host,
    (book, tell): (&dyn JobBook, Tell<'_>),
    locker: &dyn Locker,
    wait: Wait,
) -> Result<Ended> {
    let none = Credentials::none();
    let with = RunWith {
        credentials: &none,
        locking: Locking { locker, wait },
    };
    super::run_change::<C>("job-1", input, plan, host, book, tell, &with)
}

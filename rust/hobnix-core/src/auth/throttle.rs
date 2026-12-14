//! Counters of wrong answers: [`Throttle`] for sign-in and setup keys (web-serve.py `Throttle`) and [`TokenLimiter`] for token ids
//! (`token_store.py` `Limiter`, D4). Times are seconds since 1970 as `f64`; the caller passes the clock, so tests move it.

use std::collections::HashMap;
use std::time::Duration;

/// The most keys either table keeps: user names and token ids come from the network, the table must not grow without a bound.
pub const MAX_KEYS: usize = 4096;
/// Seconds a failure of a [`Throttle`] key counts.
pub const WINDOW: f64 = 600.0;
/// The longest lock of a [`Throttle`] key in seconds.
pub const MAX_LOCK: f64 = 900.0;
/// Failures of one token id in [`LIMIT_WINDOW`] seconds that lock it.
pub const LIMIT: usize = 60;
/// Seconds a failure of a token id counts.
pub const LIMIT_WINDOW: f64 = 60.0;
/// Seconds a token id stays locked (the `Retry-After` of its 429).
pub const LIMIT_LOCK: f64 = 300.0;

/// Whole seconds of `seconds`, rounded down; 0 for a negative or broken number.
fn whole(seconds: f64) -> u64 {
    Duration::try_from_secs_f64(seconds).map_or(0, |duration| duration.as_secs())
}

/// `2^n` as a float, `n` capped so huge counts give infinity instead of wrapping.
fn doubling(n: usize) -> f64 {
    2f64.powi(i32::try_from(n).unwrap_or(i32::MAX))
}

/// One key of a [`Throttle`].
#[derive(Debug, Clone)]
struct Entry {
    /// Failures in the last [`WINDOW`] seconds, oldest first.
    times: Vec<f64>,
    /// Locked until this time.
    until: f64,
    /// When the key came into the table: Python keeps a dict in insertion order, and the prune breaks ties by it.
    order: u64,
}

impl Entry {
    fn recent(&self, now: f64) -> usize {
        self.times
            .iter()
            .filter(|&&time| now - time < WINDOW)
            .count()
    }

    fn last(&self) -> f64 {
        self.times.last().copied().unwrap_or(0.0)
    }
}

/// Five failures in ten minutes lock a key for 30 s, doubling with each further failure, up to 15 minutes. The sign-in refuses only on the
/// address key; the user key just slows wrong answers ([`Throttle::slow`], #502).
#[derive(Debug, Clone, Default)]
pub struct Throttle {
    fails: HashMap<String, Entry>,
    next: u64,
}

impl Throttle {
    /// An empty table.
    pub fn new() -> Throttle {
        Throttle::default()
    }

    /// Whole seconds until the longest lock of `keys` ends (rounded up), 0 when none is locked.
    pub fn wait(&self, now: f64, keys: &[&str]) -> u64 {
        let longest = keys
            .iter()
            .filter_map(|key| self.fails.get(*key))
            .filter(|entry| entry.until > now)
            .map(|entry| entry.until - now)
            .fold(0.0, f64::max);
        whole(longest.ceil())
    }

    /// Extra seconds a wrong answer for `key` waits: 0 below 3 failures in ten minutes, then `fail_delay` doubling, at most 4 s (0 when
    /// `fail_delay` is 0).
    pub fn slow(&self, now: f64, key: &str, fail_delay: f64) -> f64 {
        let n = self.fails.get(key).map_or(0, |entry| entry.recent(now));
        if n < 3 {
            return 0.0;
        }
        let cap = if fail_delay > 0.0 { 4.0 } else { 0.0 };
        f64::min(cap, fail_delay * doubling(n - 3))
    }

    /// Counts a failure on each key; the fifth in ten minutes locks it.
    pub fn failed(&mut self, now: f64, keys: &[&str]) {
        if self.fails.len() >= MAX_KEYS {
            self.prune(now);
        }
        for key in keys {
            let order = self.next;
            let entry = self
                .fails
                .entry((*key).to_owned())
                .or_insert_with(|| Entry {
                    times: Vec::new(),
                    until: 0.0,
                    order,
                });
            if entry.order == order {
                self.next += 1;
            }
            entry.times.retain(|&time| now - time < WINDOW);
            entry.times.push(now);
            let over = entry.times.len().saturating_sub(4);
            if over > 0 {
                entry.until = now + f64::min(MAX_LOCK, 30.0 * doubling(over - 1));
            }
        }
    }

    /// Forgets the keys (a right answer).
    pub fn ok(&mut self, keys: &[&str]) {
        for key in keys {
            self.fails.remove(*key);
        }
    }

    /// Forgets every key (`hs web unlock-login`).
    pub fn clear(&mut self) {
        self.fails.clear();
    }

    /// How many keys the table holds.
    pub fn len(&self) -> usize {
        self.fails.len()
    }

    /// True when no key is held.
    pub fn is_empty(&self) -> bool {
        self.fails.is_empty()
    }

    /// Drops keys that are not locked and have no recent failure; if still over 90 %, the oldest keys that are not locked go (a locked key
    /// stays, so a flood of made-up names cannot free an address).
    fn prune(&mut self, now: f64) {
        self.fails
            .retain(|_, entry| entry.until > now || entry.recent(now) > 0);
        let mut free: Vec<(f64, u64, String)> = self
            .fails
            .iter()
            .filter(|(_, entry)| entry.until <= now)
            .map(|(key, entry)| (entry.last(), entry.order, key.clone()))
            .collect();
        free.sort_by(|left, right| left.0.total_cmp(&right.0).then(left.1.cmp(&right.1)));
        let drop = self.fails.len().saturating_sub(MAX_KEYS * 9 / 10);
        for (_, _, key) in free.into_iter().take(drop) {
            self.fails.remove(&key);
        }
    }
}

/// D4: [`LIMIT`] failures in a minute lock one token id for five minutes. A failure is a token that names an id and is wrong, expired, or
/// whose owner is gone.
#[derive(Debug, Clone, Default)]
pub struct TokenLimiter {
    fails: HashMap<String, Vec<f64>>,
    until: HashMap<String, f64>,
}

impl TokenLimiter {
    /// An empty limiter.
    pub fn new() -> TokenLimiter {
        TokenLimiter::default()
    }

    /// Seconds the id stays locked (Python `int(until - now + 0.999)`), 0 when it is free.
    pub fn locked(&self, now: f64, id: &str) -> u64 {
        whole(self.until.get(id).copied().unwrap_or(0.0) - now + 0.999)
    }

    /// Counts a failure of the id; the [`LIMIT`]th within a minute locks it and starts its count again.
    pub fn failed(&mut self, now: f64, id: &str) {
        if self.fails.len() > MAX_KEYS {
            self.fails
                .retain(|_, times| times.last().is_some_and(|&time| now - time < LIMIT_WINDOW));
            self.until.retain(|_, &mut until| until > now);
        }
        let times = self.fails.entry(id.to_owned()).or_default();
        times.retain(|&time| now - time < LIMIT_WINDOW);
        times.push(now);
        if times.len() >= LIMIT {
            times.clear();
            self.until.insert(id.to_owned(), now + LIMIT_LOCK);
        }
    }

    /// Forgets the failures of the id (a token of it worked); a running lock stays.
    pub fn ok(&mut self, id: &str) {
        self.fails.remove(id);
    }

    /// Forgets every count and lock (`hs web unlock-login`).
    pub fn clear(&mut self) {
        self.fails.clear();
        self.until.clear();
    }
}

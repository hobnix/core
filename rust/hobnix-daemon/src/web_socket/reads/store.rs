//! The answers of the reads, kept for the ttl of their entry (`Reads` of scripts/web-serve.py): one run per question at a time, so ten
//! viewers cost one call; an error never replaces a good answer.

use super::settings::ReadSettings;
use super::shape::shape;
use crate::web_socket::page::PagePlaces;
use hobnix_core::api::allow::{Read, Reads};
use hobnix_core::system::Host;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// The words of the command line after `hs sys`: what a read is asked as, and the key of its answer.
pub(super) type Key = Vec<String>;

/// One answer: the HTTP status and the JSON body.
#[derive(Debug, Clone)]
pub(super) struct Answer {
    pub(super) code: u16,
    pub(super) body: Value,
}

#[derive(Debug, Clone)]
struct Entry {
    at: Instant,
    answer: Answer,
}

#[derive(Debug, Default)]
pub(super) struct State {
    cache: HashMap<Key, Entry>,
    refreshing: HashSet<Key>,
    /// Counted up by `clear`: a run that began before it must not put its older answer back.
    generation: u64,
    /// What somebody asked for, with when: the warm-up keeps it fresh, also reads with arguments.
    pub(super) seen: HashMap<Key, (Read, Instant)>,
    /// When a read was asked last.
    pub(super) asked: Option<Instant>,
}

/// What a read gave: status, body, and the seconds for `X-HS-Age` (None: just read, no header).
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    /// The HTTP status.
    pub code: u16,
    /// The JSON body.
    pub body: Value,
    /// Seconds old; None when the answer was not kept.
    pub age: Option<u64>,
}

#[derive(Debug)]
pub(super) struct Inner {
    pub(super) host: Host,
    pub(super) settings: ReadSettings,
    pub(super) page: PagePlaces,
    pub(super) reads: Reads,
    state: Mutex<State>,
    /// One lock per question, so that two equal reads run once.
    locks: Mutex<HashMap<Key, Arc<Mutex<()>>>>,
}

/// The allowlist, the cache and the warm-up of the reads.
#[derive(Debug, Clone)]
pub struct ReadStore {
    pub(super) inner: Arc<Inner>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // a thread that panicked while it held the lock left the data as it was
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ReadStore {
    /// A store over the reads of the core; None when the list of the core cannot be read (a test reads all of it).
    pub fn new(host: Host, settings: ReadSettings, page: PagePlaces) -> Option<ReadStore> {
        Some(ReadStore {
            inner: Arc::new(Inner {
                host,
                settings,
                page,
                reads: Reads::core().ok()?,
                state: Mutex::new(State::default()),
                locks: Mutex::new(HashMap::new()),
            }),
        })
    }

    /// Forget every answer, for a change that makes them old (a run that began before this does not put its answer back).
    pub fn clear(&self) {
        let mut state = locked(&self.inner.state);
        state.cache.clear();
        state.generation += 1;
    }

    /// The answer to `read` as `argv` (the words of its command line) for `actor`. Stale while revalidate: an answer past its ttl but not
    /// older than `min(ttl * stale_factor, stale_max)` is given at once and read again by a thread; older ones, ttl 0 reads and `fresh`
    /// (the refresh button) wait for a run.
    pub fn get(&self, read: &Read, argv: &[String], actor: &str, fresh: bool) -> Fetched {
        let inner = &self.inner;
        let ttl = read.cache.ttl;
        let key: Key = argv.to_vec();
        let now = Instant::now();
        let hit = {
            let mut state = locked(&inner.state);
            state.asked = Some(now);
            if ttl > 0 && !fresh {
                if !read.cache.nocache {
                    state.seen.insert(key.clone(), (read.clone(), now));
                }
                state.cache.get(&key).cloned()
            } else {
                None
            }
        };
        if fresh {
            let (answer, _) = inner.fetch(read, &key, actor, true);
            return Fetched {
                code: answer.code,
                body: answer.body,
                age: Some(0),
            };
        }
        if let Some(entry) = hit {
            let age = entry.at.elapsed().as_secs_f64();
            let fresh_for = u64_secs(ttl);
            let stale_until =
                (fresh_for * inner.settings.stale_factor).min(inner.settings.stale_max);
            if age < fresh_for || (age < stale_until && !read.cache.ondemand) {
                if age >= fresh_for {
                    self.refresh_async(read, key);
                }
                return Fetched {
                    code: entry.answer.code,
                    body: entry.answer.body,
                    age: Some(whole_seconds(age)),
                };
            }
        }
        let (answer, stamp) = inner.fetch(read, &key, actor, false);
        Fetched {
            code: answer.code,
            body: answer.body,
            age: stamp.map(|at| whole_seconds(at.elapsed().as_secs_f64())),
        }
    }

    /// Read again on a thread of its own, once for each question at a time.
    fn refresh_async(&self, read: &Read, key: Key) {
        if !locked(&self.inner.state).refreshing.insert(key.clone()) {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let read = read.clone();
        std::thread::spawn(move || {
            inner.fetch(&read, &key, "", false);
            locked(&inner.state).refreshing.remove(&key);
        });
    }

    /// How old the kept answer of `key` is, in seconds.
    pub(super) fn age(&self, key: &[String]) -> Option<f64> {
        locked(&self.inner.state)
            .cache
            .get(key)
            .map(|entry| entry.at.elapsed().as_secs_f64())
    }

    /// Makes the kept answer of `key` `seconds` older, for a test.
    #[cfg(test)]
    pub(super) fn age_for_test(&self, key: &[String], seconds: u64) {
        if let Some(entry) = locked(&self.inner.state).cache.get_mut(key) {
            entry.at -= std::time::Duration::from_secs(seconds);
        }
    }

    /// The state, for the warm-up.
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        locked(&self.inner.state)
    }
}

impl Inner {
    /// One run per question at a time; an answer younger than the ttl (read by someone else meanwhile) is reused. `force`: run now.
    /// The instant is the one the answer is kept under, None when it was not kept.
    pub(super) fn fetch(
        &self,
        read: &Read,
        key: &Key,
        actor: &str,
        force: bool,
    ) -> (Answer, Option<Instant>) {
        let question = Arc::clone(locked(&self.locks).entry(key.clone()).or_default());
        let _only_one = locked(&question);
        let (generation, hit) = {
            let state = locked(&self.state);
            (state.generation, state.cache.get(key).cloned())
        };
        if let Some(entry) = hit
            && !force
            && entry.at.elapsed().as_secs_f64() < u64_secs(read.cache.ttl)
        {
            return (entry.answer, Some(entry.at));
        }
        let stamp = Instant::now();
        let (rc, out) = self.host.scripts().sys_read(key, actor);
        let (code, body) = shape(read.kind, rc, &out);
        let answer = Answer { code, body };
        // a read with ttl 0 is never kept: its questions (a path in a file manager) are without end
        let keep = code == 200 && !read.cache.nocache && read.cache.ttl > 0;
        if keep {
            let mut state = locked(&self.state);
            if generation == state.generation {
                state.cache.insert(
                    key.clone(),
                    Entry {
                        at: stamp,
                        answer: answer.clone(),
                    },
                );
                return (answer, Some(stamp));
            }
        }
        // the run was a read of its own: an age of the time it took, as web-serve.py shows for what it kept
        let age_shown = (code == 200 && !read.cache.nocache).then_some(stamp);
        (answer, age_shown)
    }
}

/// A ttl in seconds as a number to compare ages with.
fn u64_secs(seconds: u64) -> f64 {
    // a ttl is at most an hour
    f64::from(u32::try_from(seconds).unwrap_or(u32::MAX))
}

/// An age as whole seconds, as `str(int(age))`.
fn whole_seconds(age: f64) -> u64 {
    std::time::Duration::try_from_secs_f64(age).map_or(0, |age| age.as_secs())
}

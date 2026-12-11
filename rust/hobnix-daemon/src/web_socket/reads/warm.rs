//! The warm-up (`Warmer` of scripts/web-serve.py): the common reads are read again about every ttl while somebody uses the interface, so
//! that the first click is already kept.

use super::store::{Key, ReadStore};
use hobnix_core::api::allow::{Read, Topic};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the pages need first after sign-in (web-serve.py `WARM`).
const WARM: &[&[&str]] = &[
    &["status"],
    &["deck"],
    &["monitor", "disks"],
    &["ct", "list"],
    &["shares", "overview"],
    &["users", "list"],
    &["users", "groups"],
    &["backup", "overview"],
    &["backup", "state"],
    &["pool", "info"],
    &["health", "next"],
    &["vault", "list"],
    &["jobs", "running"],
    &["disk-health", "list"],
    &["cache", "state"],
];

/// How long the warm-up thread waits between two looks.
const LOOK_EVERY: Duration = Duration::from_secs(3);

impl ReadStore {
    /// Starts the warm-up on a thread of its own. It ends when the last clone of the store is gone.
    pub fn start_warmer(&self) {
        let inner = Arc::downgrade(&self.inner);
        std::thread::spawn(move || {
            while let Some(inner) = inner.upgrade() {
                let store = ReadStore { inner };
                if store.is_active() {
                    store.warm_once();
                }
                drop(store);
                std::thread::sleep(LOOK_EVERY);
            }
        });
    }

    /// Whether somebody uses the interface: a read was asked lately and the storage is not locked.
    fn is_active(&self) -> bool {
        let asked = self.state().asked;
        asked.is_some_and(|at| at.elapsed().as_secs_f64() < self.inner.settings.warm_active)
            && !self.inner.page.is_locked()
    }

    /// One round: reads that are not kept or older than their time are read now, one after the other. Gives how many were run.
    pub(super) fn warm_once(&self) -> usize {
        let mut run = 0;
        for (read, key, every) in self.warm_targets() {
            if !self.is_active() {
                break;
            }
            if self.age(&key).is_none_or(|age| age >= every) {
                self.inner.fetch(&read, &key, "", false);
                run += 1;
                std::thread::sleep(self.inner.settings.warm_pause);
            }
        }
        run
    }

    /// Every read the warm-up keeps fresh and how often: the common ones, those somebody asked for lately (with their arguments), and,
    /// when switched on, every other read without arguments. A read with a live topic belongs to the collector and is left out.
    pub(super) fn warm_targets(&self) -> Vec<(Read, Key, f64)> {
        let inner = &self.inner;
        let mut out = Vec::new();
        let mut done: HashSet<Key> = HashSet::new();
        let mut add = |read: &Read, key: Key, every: f64| {
            let has_topic = match &read.topic {
                Some(Topic::Name(_)) => true,
                Some(Topic::Pool(..)) => key.len() > read.words.len(),
                None => false,
            };
            let cache = read.cache;
            if cache.ttl > 0
                && !has_topic
                && !cache.nocache
                && !cache.ondemand
                && done.insert(key.clone())
            {
                out.push((read.clone(), key, every));
            }
        };
        let ttl = |read: &Read| f64::from(u32::try_from(read.cache.ttl).unwrap_or(u32::MAX));
        for words in WARM {
            if let Some((read, argv)) = inner.reads.resolve(words, &[]) {
                add(read, argv, ttl(read));
            }
        }
        let mut seen: Vec<(Read, Key, Instant)> = self
            .state()
            .seen
            .iter()
            .map(|(key, (read, at))| (read.clone(), key.clone(), *at))
            .collect();
        seen.sort_by_key(|(_, _, at)| std::cmp::Reverse(*at));
        for (read, key, at) in &seen {
            if at.elapsed().as_secs_f64() < inner.settings.seen_for {
                add(read, key.clone(), ttl(read));
            }
        }
        if inner.settings.warm_all {
            for entry in inner
                .reads
                .entries()
                .iter()
                .filter(|entry| entry.args.is_empty())
            {
                let words: Vec<&str> = entry.words.iter().map(String::as_str).collect();
                if let Some((found, argv)) = inner.reads.resolve(&words, &[]) {
                    add(found, argv, ttl(found).max(inner.settings.warm_idle_ttl));
                }
            }
        }
        out
    }
}

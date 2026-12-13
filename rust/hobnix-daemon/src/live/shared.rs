//! What the tasks of the collector share: the table of topics, the store, and the books of what was read (`Collector` of
//! `scripts/live-collect.py`). Two locks, always taken in this order: the store, then the books.

use crate::journal::Journal;
use hobnix_core::db::live_store::{Counts, Document, LiveStore};
use hobnix_core::jobs::now_whole_seconds;
use hobnix_core::live::rules::{self, Request, Standing, Woken};
use hobnix_core::live::settings::Settings;
use hobnix_core::live::topics::{self, Topic};
use hobnix_core::log::Level;
use hobnix_core::system::Host;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::{Notify, Semaphore};
use tokio::time::Instant;

/// A topic's capability answer counts this long (`CAP_TTL`).
pub(super) const CAPABILITY_TTL: Duration = Duration::from_mins(1);

/// What was read, kept in memory: a read that changed nothing needs no SQL.
#[derive(Debug, Default)]
pub(super) struct Books {
    /// The documents, as the table has them.
    pub(super) docs: BTreeMap<String, Document>,
    /// Milliseconds of the last read of each topic.
    pub(super) took_ms: BTreeMap<String, u64>,
    /// When each topic was last read: on the monotonic clock, and in seconds of the epoch (the heartbeat's `read`).
    pub(super) last_read: BTreeMap<String, (Instant, i64)>,
    /// Topics whose last read failed.
    pub(super) failing: BTreeSet<String>,
    /// Topics whose pending wake came only from the group `any`.
    pub(super) soft: BTreeSet<String>,
    /// The end and the length in seconds of every read of the last window.
    pub(super) busy: VecDeque<(Instant, f64)>,
    /// What the store did since the start, for the heartbeat.
    pub(super) counts: Counts,
    /// The answers about capabilities, and when they were asked.
    pub(super) capabilities: BTreeMap<String, (Instant, bool)>,
    /// The leases of the web server: topic (`*` = every topic) to the second the lease runs out.
    pub(super) leases: BTreeMap<String, i64>,
}

/// The collector's shared state.
#[derive(Debug)]
pub struct Shared {
    settings: Settings,
    topics: Vec<Topic>,
    problems: Vec<String>,
    host: Arc<Host>,
    journal: Journal,
    store: Mutex<LiveStore>,
    books: Mutex<Books>,
    wakes: BTreeMap<String, Arc<Notify>>,
    busy: BTreeMap<String, Arc<tokio::sync::Mutex<()>>>,
    reads: Arc<Semaphore>,
    started: i64,
}

pub(super) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// The state for `table`, with the documents of the store loaded.
    pub fn new(
        settings: Settings,
        table: Vec<Topic>,
        store: LiveStore,
        host: Arc<Host>,
        journal: Journal,
    ) -> Shared {
        let graph = topics::graph(&table);
        let docs = store.load().unwrap_or_else(|error| {
            journal.write(Level::Warn, "live_load", &[("error", &error.to_string())]);
            BTreeMap::new()
        });
        let wakes = table
            .iter()
            .map(|topic| (topic.name.clone(), Arc::new(Notify::new())))
            .collect();
        let busy = table
            .iter()
            .map(|topic| (topic.name.clone(), Arc::default()))
            .collect();
        Shared {
            reads: Arc::new(Semaphore::new(settings.parallel)),
            settings,
            topics: table,
            problems: graph.problems,
            host,
            journal,
            store: Mutex::new(store),
            books: Mutex::new(Books {
                docs,
                ..Books::default()
            }),
            wakes,
            busy,
            started: now_whole_seconds(),
        }
    }

    pub(super) fn topics(&self) -> &[Topic] {
        &self.topics
    }

    pub(super) fn problems(&self) -> &[String] {
        &self.problems
    }

    pub(super) fn settings(&self) -> &Settings {
        &self.settings
    }

    pub(super) fn host(&self) -> &Arc<Host> {
        &self.host
    }

    pub(super) fn journal(&self) -> Journal {
        self.journal
    }

    pub(super) fn store(&self) -> MutexGuard<'_, LiveStore> {
        locked(&self.store)
    }

    pub(super) fn books(&self) -> MutexGuard<'_, Books> {
        locked(&self.books)
    }

    pub(super) fn reads(&self) -> &Arc<Semaphore> {
        &self.reads
    }

    pub(super) fn started(&self) -> i64 {
        self.started
    }

    /// The wake of a topic: a refresh sets it, the topic's task waits for it.
    pub(super) fn wake_of(&self, name: &str) -> Option<&Arc<Notify>> {
        self.wakes.get(name)
    }

    /// One read of a topic at a time: a wave and the topic's own task never read it together.
    pub(super) fn busy_of(&self, name: &str) -> Option<&Arc<tokio::sync::Mutex<()>>> {
        self.busy.get(name)
    }

    /// True while an open stream of the web server wants the topic (a lease that has not run out).
    pub(super) fn leased(books: &Books, name: &str, now: i64) -> bool {
        let until = |key: &str| books.leases.get(key).copied().unwrap_or(0);
        until(name).max(until("*")) > now
    }

    /// What the pacing needs to know about a topic now.
    pub(super) fn standing(&self, topic: &Topic) -> Standing {
        let now = now_whole_seconds();
        let books = self.books();
        Standing {
            leased: Shared::leased(&books, &topic.name, now),
            failing: books.failing.contains(&topic.name),
            took_ms: books.took_ms.get(&topic.name).copied().unwrap_or(0),
            load: self.load(&books),
        }
    }

    /// Busy cores over the look-back: seconds of read time per second.
    pub(super) fn load(&self, books: &Books) -> f64 {
        let window = self.settings.window;
        let sum: f64 = books
            .busy
            .iter()
            .filter(|(end, _)| end.elapsed() <= window)
            .map(|(_, secs)| secs)
            .sum();
        sum / window.as_secs_f64()
    }

    /// Wakes the topics `request` names, as `refresh` of the Python collector does; one journal line says which.
    pub fn refresh(&self, request: &Request) -> Vec<String> {
        let now = now_whole_seconds();
        let idle_now = |topic: &Topic| {
            topic.idle.is_some() && !Shared::leased(&self.books(), &topic.name, now)
        };
        let (woken, skipped) = rules::wake(request, &self.topics, idle_now);
        let mut names = Vec::new();
        for Woken { name, hard } in woken {
            let mut books = self.books();
            if hard {
                books.soft.remove(&name);
            } else {
                books.soft.insert(name.clone());
            }
            drop(books);
            if let Some(wake) = self.wake_of(&name) {
                wake.notify_one();
            }
            names.push(name);
        }
        self.journal.write(
            Level::Debug,
            "live_refresh",
            &[
                ("topics", &names.join(",")),
                ("idle_skipped", &skipped.to_string()),
            ],
        );
        names
    }
}

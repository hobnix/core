//! What the tasks of the collector share: the table of topics, the store, and the books of what was read (`Collector` of
//! `scripts/live-collect.py`). Two locks, always taken in this order: the store, then the books.

use super::table::Table;
use crate::journal::Journal;
use hobnix_core::db::live_store::{Counts, Document, LiveStore};
use hobnix_core::jobs::now_whole_seconds;
use hobnix_core::live::rules::{self, Request, Standing, Woken};
use hobnix_core::live::settings::Settings;
use hobnix_core::live::topics::Topic;
use hobnix_core::log::Level;
use hobnix_core::system::Host;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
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
    /// When the reads of each topic started, in the last window.
    pub(super) reads_at: BTreeMap<String, VecDeque<Instant>>,
    /// Topics said to be read much more often than their interval (said once).
    pub(super) said: BTreeSet<String>,
    /// The end and the length in seconds of every read of the last window.
    pub(super) busy: VecDeque<(Instant, f64)>,
    /// What the store did since the start, for the heartbeat.
    pub(super) counts: Counts,
    /// The answers about capabilities, and when they were asked.
    pub(super) capabilities: BTreeMap<String, (Instant, bool)>,
    /// The leases of the web server: topic (`*` = every topic) to the second the lease runs out.
    pub(super) leases: BTreeMap<String, i64>,
    /// The time in milliseconds of the first trigger that waits for its read: the start of the delay measure (#486).
    pub(super) triggers: BTreeMap<String, i64>,
    /// The generations of the change counters at the last look; None until the first look, which is only the baseline.
    pub(super) seen: Option<BTreeMap<String, i64>>,
    /// Changed topics that wait for the next wave.
    pub(super) pending: BTreeSet<String>,
}

impl Books {
    /// Drops what is kept of a topic that went away.
    pub(super) fn forget(&mut self, name: &str) {
        self.docs.remove(name);
        self.took_ms.remove(name);
        self.last_read.remove(name);
        self.failing.remove(name);
        self.soft.remove(name);
        self.reads_at.remove(name);
        self.said.remove(name);
        self.triggers.remove(name);
        self.pending.remove(name);
    }
}

/// The collector's shared state.
#[derive(Debug)]
pub struct Shared {
    settings: Settings,
    /// The topics of the core table: they stay while the collector runs.
    core: Vec<Topic>,
    table: RwLock<Arc<Table>>,
    wave_wake: Arc<Notify>,
    rescan: Arc<Notify>,
    events: BTreeMap<String, Vec<String>>,
    host: Arc<Host>,
    journal: Journal,
    store: Mutex<LiveStore>,
    books: Mutex<Books>,
    reads: Arc<Semaphore>,
    started: i64,
    cpu_at_start: f64,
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
        let cpu_at_start = host.kernel().process_cpu_seconds().unwrap_or(0.0);
        let docs = store.load().unwrap_or_else(|error| {
            journal.write(Level::Warn, "live_load", &[("error", &error.to_string())]);
            BTreeMap::new()
        });
        Shared {
            reads: Arc::new(Semaphore::new(settings.parallel)),
            settings,
            core: table.clone(),
            table: RwLock::new(Arc::new(Table::new(table, None))),
            wave_wake: Arc::default(),
            rescan: Arc::default(),
            events: BTreeMap::new(),
            host,
            journal,
            store: Mutex::new(store),
            books: Mutex::new(Books {
                docs,
                ..Books::default()
            }),
            started: now_whole_seconds(),
            cpu_at_start,
        }
    }

    /// The named events (`event-topics.tsv`): the topics or `@groups` each kind of event refreshes.
    #[must_use]
    pub fn with_events(mut self, events: BTreeMap<String, Vec<String>>) -> Shared {
        self.events = events;
        self
    }

    /// The topics as they are now.
    pub(super) fn table(&self) -> Arc<Table> {
        Arc::clone(&self.table.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Sets the live reads of the extension packages beside the core topics. The names that went away or changed, and the topics that
    /// are new or changed.
    pub(super) fn set_extensions(&self, found: &[Topic]) -> (Vec<String>, Vec<Topic>) {
        let before = self.table();
        let mut list = self.core.clone();
        list.extend(found.iter().cloned());
        let after = Table::new(list, Some(&before));
        let gone = before
            .topics
            .iter()
            .filter(|topic| after.topic(&topic.name) != Some(topic))
            .map(|topic| topic.name.clone())
            .collect();
        let new = after
            .topics
            .iter()
            .filter(|topic| before.topic(&topic.name) != Some(topic))
            .cloned()
            .collect();
        *self.table.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(after);
        (gone, new)
    }

    /// The wake of the task that lists the extension packages: a counter of an unknown `ext-` topic asks for it.
    pub(super) fn rescan(&self) -> &Arc<Notify> {
        &self.rescan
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

    /// The CPU seconds that this process and its children had used when the collector began.
    pub(super) fn cpu_at_start(&self) -> f64 {
        self.cpu_at_start
    }

    pub(super) fn started(&self) -> i64 {
        self.started
    }

    /// The wake of a topic: a refresh sets it, the topic's task waits for it.
    pub(super) fn wake_of(&self, name: &str) -> Option<Arc<Notify>> {
        self.table().wakes.get(name).map(Arc::clone)
    }

    /// One read of a topic at a time: a wave and the topic's own task never read it together.
    pub(super) fn busy_of(&self, name: &str) -> Option<Arc<tokio::sync::Mutex<()>>> {
        self.table().busy.get(name).map(Arc::clone)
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

    pub(super) fn topic(&self, name: &str) -> Option<Topic> {
        self.table().topic(name).cloned()
    }

    pub(super) fn wave_wake(&self) -> &Arc<Notify> {
        &self.wave_wake
    }

    /// A topic got a new generation: queue it when another topic needs it (the wave task takes the whole set at once).
    pub(super) fn changed(&self, name: &str) {
        if self.table().needed.contains(name) {
            self.books().pending.insert(name.to_string());
            self.wave_wake.notify_one();
        }
    }

    /// The changed topics that wait for a wave, taken.
    pub(super) fn take_pending(&self) -> BTreeSet<String> {
        std::mem::take(&mut self.books().pending)
    }

    /// A demand topic that no open page wants now: a group wake and a wave pass it by.
    pub(super) fn idle_now(&self, topic: &Topic) -> bool {
        topic.idle.is_some() && !Shared::leased(&self.books(), &topic.name, now_whole_seconds())
    }

    /// Takes the new counters: the names whose generation moved since the last look and the second each moved. The first look only sets
    /// the baseline. Counters of our own documents (`live:`) and of the old table `reads` are never a request.
    pub(super) fn advance_counters(
        &self,
        counters: &BTreeMap<String, (i64, i64)>,
    ) -> Vec<(String, i64)> {
        let now: BTreeMap<String, i64> = counters
            .iter()
            .map(|(name, (generation, _))| (name.clone(), *generation))
            .collect();
        let Some(before) = self.books().seen.replace(now) else {
            return Vec::new();
        };
        counters
            .iter()
            .filter(|(name, (generation, _))| {
                before.get(*name) != Some(generation)
                    && !name.starts_with("live:")
                    && !name.starts_with("reads:")
            })
            .map(|(name, (_, time))| (name.clone(), *time))
            .collect()
    }

    /// Takes the leases of the web server; the demand topics that have one now and had none before. A lease is the reason to read such a
    /// topic at once: a page was opened.
    pub(super) fn replace_leases(&self, new: BTreeMap<String, i64>, now: i64) -> Vec<String> {
        let table = self.table();
        let mut books = self.books();
        let was: BTreeSet<&str> = table
            .topics
            .iter()
            .filter(|topic| Shared::leased(&books, &topic.name, now))
            .map(|topic| topic.name.as_str())
            .collect();
        let was: BTreeSet<String> = was.into_iter().map(str::to_string).collect();
        books.leases = new;
        let mut wake: Vec<String> = table
            .topics
            .iter()
            .filter(|topic| topic.idle.is_some() && !was.contains(&topic.name))
            .filter(|topic| Shared::leased(&books, &topic.name, now))
            .map(|topic| topic.name.clone())
            .collect();
        wake.sort();
        wake
    }

    /// Wakes the topics `request` names, as `refresh` of the Python collector does; one journal line says which. `since` is the time in
    /// milliseconds that the change was counted: the start of the delay measure (now when it is None).
    pub fn refresh(&self, request: &Request, since: Option<i64>) -> Vec<String> {
        let (woken, skipped) =
            rules::wake(request, &self.table().topics, |topic| self.idle_now(topic));
        let trigger = since.unwrap_or_else(now_millis);
        let mut names = Vec::new();
        for Woken { name, hard } in woken {
            let mut books = self.books();
            if hard {
                books.soft.remove(&name);
            } else {
                books.soft.insert(name.clone());
            }
            books.triggers.entry(name.clone()).or_insert(trigger);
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

    /// Refreshes by a word as the counters and the watchers say it: `event:<kind>` is the topics (or groups) that event lists, `@group`
    /// is a group, anything else a topic. A kind that lists nothing refreshes the group `@system`.
    pub fn refresh_word(&self, word: &str, since: Option<i64>) -> Vec<String> {
        let Some(kind) = word.strip_prefix("event:") else {
            return self.refresh(&Request::parse(word), since);
        };
        let listed = self.events.get(kind).filter(|words| !words.is_empty());
        let words = listed
            .cloned()
            .unwrap_or_else(|| vec!["@system".to_string()]);
        if words.iter().any(|each| each.starts_with('@')) {
            // a kind that lists groups: each word asks as it always did
            return words
                .iter()
                .flat_map(|each| self.refresh(&Request::parse(each), since))
                .collect();
        }
        self.refresh(&Request::Names(words.into_iter().collect()), since)
    }
}

/// The clock in milliseconds of the epoch.
pub(super) fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

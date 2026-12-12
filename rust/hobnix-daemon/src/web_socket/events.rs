//! The hub behind `/api/events` (#1431 step 6b, ADR 0037 rule 19, `Events` of scripts/web-serve.py): a watcher follows the change counters,
//! the heartbeat of the collector and the event log, and hands every change to each open stream. A stream is a bounded queue of [`Item`]s;
//! one that falls behind is emptied and told to `Resync` (ADR 0005 rule 7), the hub never waits for it. The socket operation that carries a
//! stream to hobnix-web is the next step; this module is what it reads from.
//!
//! Not in this step: the datagram that wakes the watcher at once (the watcher polls every second, as web-serve.py does without the
//! socket) and the numbers of `hs live measure`.

mod serve;
mod stream;
mod watch;

pub use serve::{Opened, PING, run, subscribe};
pub use stream::{Item, Stream};

use hobnix_core::db::events::EventRow;
use hobnix_core::system::Host;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;
use stream::Queue;
use watch::Watch;

/// Streams open at once (`HS_WEB_EVENTS_MAX` of web-serve.py, 32).
pub const MAX_STREAMS: usize = 32;

/// Where the hub reads from.
#[derive(Debug, Clone)]
pub struct HubSettings {
    /// The state database (`HS_STATE_DB`).
    pub state_db: PathBuf,
    /// The settings folder, for `historyStore`.
    pub settings_dir: PathBuf,
}

/// The one hub of the daemon.
pub struct EventHub {
    settings: HubSettings,
    streams: Mutex<Vec<Arc<Queue>>>,
    watch: Mutex<Watch>,
    /// Set when a stream came or changed its topics: the lease thread writes at once.
    lease_now: (Mutex<bool>, Condvar),
    /// Called once per round that saw a change made outside the web interface: the read cache is cleared.
    on_change: Box<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for EventHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventHub").finish_non_exhaustive()
    }
}

/// A lock whose holder panicked is still a lock: nothing here is left half done.
fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What `subscribe` gives back: the topics that are new to the stream and the generation of each, so that a page can see a change that
/// came between its read and the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscribed {
    /// The topics added, sorted.
    pub added: Vec<String>,
    /// The generation of each added topic that has one.
    pub generations: BTreeMap<String, i64>,
}

impl EventHub {
    /// A hub that reads `settings`; `on_change` clears the read cache.
    pub fn new(settings: HubSettings, on_change: Box<dyn Fn() + Send + Sync>) -> Arc<EventHub> {
        Arc::new(EventHub {
            settings,
            streams: Mutex::new(Vec::new()),
            watch: Mutex::new(Watch::default()),
            lease_now: (Mutex::new(false), Condvar::new()),
            on_change,
        })
    }

    /// A new stream; None when [`MAX_STREAMS`] are open. `topics` None wants every `changed` (a client that names none); `sid` is the id the
    /// page chose (empty: none) and `owner` the session it belongs to, so that only that session can change the topics.
    pub fn open(
        self: &Arc<EventHub>,
        topics: Option<BTreeSet<String>>,
        sid: &str,
        owner: &str,
    ) -> Option<Stream> {
        let mut streams = held(&self.streams);
        if streams.len() >= MAX_STREAMS {
            return None;
        }
        let queue = Arc::new(Queue::new(topics, sid, owner));
        streams.push(Arc::clone(&queue));
        Some(Stream::new(queue, Arc::clone(self)))
    }

    pub(crate) fn close(&self, queue: &Arc<Queue>) {
        held(&self.streams).retain(|open| !Arc::ptr_eq(open, queue));
    }

    /// How many streams are open.
    pub fn open_count(&self) -> usize {
        held(&self.streams).len()
    }

    /// Replaces the topics of the open stream `sid` of `owner`; None when there is no such stream (of this owner).
    pub fn subscribe(
        &self,
        sid: &str,
        owner: &str,
        topics: &BTreeSet<String>,
    ) -> Option<Subscribed> {
        let queue = held(&self.streams)
            .iter()
            .find(|open| !sid.is_empty() && open.sid == sid)
            .cloned()?;
        if queue.owner != owner {
            return None;
        }
        let old = queue.replace_topics(Some(topics.clone()));
        let counters = held(&self.watch).counters.clone().unwrap_or_default();
        let had_all = old.as_ref().is_none_or(|old| old.contains("*"));
        let added: Vec<String> = topics
            .iter()
            .filter(|topic| {
                topic.as_str() != "*"
                    && old.as_ref().is_some_and(|old| !old.contains(*topic))
                    && !had_all
            })
            .cloned()
            .collect();
        let generations = added
            .iter()
            .filter_map(|topic| {
                let found = counters
                    .get(&format!("live:{topic}"))
                    .or_else(|| counters.get(topic))?;
                Some((topic.clone(), *found))
            })
            .collect();
        Some(Subscribed { added, generations })
    }

    /// The topics the open streams want, for the leases: the union of their sets; a stream without a set, or with `*`, wants every topic.
    pub fn demanded(&self) -> BTreeSet<String> {
        let mut wanted = BTreeSet::new();
        for open in held(&self.streams).iter() {
            match open.topics() {
                Some(topics) if !topics.contains("*") => wanted.extend(topics),
                _ => return BTreeSet::from(["*".to_owned()]),
            }
        }
        wanted
    }

    /// Hands `item` to every stream that wants it (a `changed` only to the streams that subscribed to its topic).
    pub fn feed(&self, item: &Item) {
        let streams: Vec<Arc<Queue>> = held(&self.streams).clone();
        for queue in streams {
            queue.offer(item);
        }
    }

    /// One watcher round: counters, event log, heartbeat.
    pub fn poll(&self, now: i64) {
        self.poll_counters();
        self.poll_events();
        self.poll_heartbeat(now);
    }

    /// Asks the lease thread to write the leases now.
    pub(crate) fn wake_leases(&self) {
        *held(&self.lease_now.0) = true;
        self.lease_now.1.notify_one();
    }

    /// Starts the watcher (a round every second) and the lease writer (every 10 seconds while a stream is open, at once when one comes
    /// or changes its topics). Both end when the hub is gone.
    pub fn start(self: &Arc<EventHub>, host: Host) {
        let watcher = Arc::downgrade(self);
        std::thread::spawn(move || watch_loop(&watcher));
        let leaser = Arc::downgrade(self);
        std::thread::spawn(move || lease_loop(&leaser, &host));
    }

    /// An event row as an item.
    pub(crate) fn domain(row: EventRow) -> Item {
        Item::Domain(Box::new(row))
    }

    pub(crate) fn settings(&self) -> &HubSettings {
        &self.settings
    }

    pub(crate) fn changed_outside(&self) {
        (self.on_change)();
    }

    pub(crate) fn watch(&self) -> MutexGuard<'_, Watch> {
        held(&self.watch)
    }
}

/// Seconds between two rounds of the watcher (`events_watch`).
const WATCH_EVERY: Duration = Duration::from_secs(1);
/// Seconds between two renewals of the leases while a stream is open (`lease_every`).
const LEASE_EVERY: Duration = Duration::from_secs(10);
/// A page that registers several topics in a row is one write.
const LEASE_SETTLE: Duration = Duration::from_millis(50);

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

fn watch_loop(hub: &Weak<EventHub>) {
    while let Some(hub) = hub.upgrade() {
        hub.poll(now_seconds());
        drop(hub);
        std::thread::sleep(WATCH_EVERY);
    }
}

fn lease_loop(hub: &Weak<EventHub>, host: &Host) {
    loop {
        let Some(hub) = hub.upgrade() else {
            return;
        };
        let topics: Vec<String> = hub.demanded().into_iter().collect();
        // best effort: no database, a busy one: the collector runs the topics at their idle interval
        if !topics.is_empty() {
            let _leased = host.scripts().demand_put(&topics);
        }
        let woken = {
            let (flag, wake) = &hub.lease_now;
            let guard = held(flag);
            let (mut guard, _timeout) = wake
                .wait_timeout_while(guard, LEASE_EVERY, |woken| !*woken)
                .unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };
        drop(hub);
        if woken {
            std::thread::sleep(LEASE_SETTLE);
        }
    }
}

#[cfg(test)]
mod tests;

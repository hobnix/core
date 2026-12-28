//! The live collector of the daemon (ADR 0026, hobnix/core#1341 step 5d). It replaces `hs-live` (`scripts/live-collect.py`) behind
//! `daemonLiveCollect`: one task for each topic of `live-topics.tsv` reads it at its interval (`hs sys <words>` as a child process),
//! keeps the changed output in the table `live` (`hobnix_core::db::live_store`), and a heartbeat row says that it runs. The decisions
//! (what a read writes, how long a topic waits, which topics a refresh wakes) are `hobnix_core::live::rules`.
//!
//! This part: reads, the refresh of topics, the heartbeat, the waves of dependent topics, the watch of the change counters and the
//! leases, the watchers of Docker and Incus, the load file, and the live reads and snapshots of extension packages. The extensions
//! themselves run as before: their host is not part of the daemon.

mod beat;
mod counters;
mod extensions;
mod load;
mod read;
mod shared;
mod stream;
mod table;
mod topic;
mod watchers;
mod wave;

pub use shared::Shared;

use crate::journal::Journal;
use hobnix_core::db::live_store::LiveStore;
use hobnix_core::live::settings::Settings;
use hobnix_core::live::topics;
use hobnix_core::log::Level;
use hobnix_core::system::Host;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinSet;

/// Runs every topic and the heartbeat until the shutdown token turns true.
pub async fn run(shared: Arc<Shared>, mut shutdown: watch::Receiver<bool>) {
    let mut tasks = JoinSet::new();
    for topic in &shared.table().topics {
        tasks.spawn(topic::run(
            Arc::clone(&shared),
            topic.clone(),
            shutdown.clone(),
        ));
    }
    tasks.spawn(extensions::run(Arc::clone(&shared), shutdown.clone()));
    tasks.spawn(beat::run(Arc::clone(&shared), shutdown.clone()));
    tasks.spawn(wave::run(Arc::clone(&shared), shutdown.clone()));
    tasks.spawn(counters::run(Arc::clone(&shared), shutdown.clone()));
    for source in [watchers::Source::Docker, watchers::Source::Incus] {
        tasks.spawn(watchers::run(Arc::clone(&shared), source, shutdown.clone()));
    }
    while !*shutdown.borrow() {
        tokio::select! {
            // cancel safe: `changed` loses nothing when the other branch wins
            changed = shutdown.changed() => {
                if changed.is_err() {
                    break;
                }
            }
            ended = tasks.join_next() => {
                // a task that ends is a failure the supervisor must see, unless the shutdown is what ended it
                if ended.is_some() {
                    if !*shutdown.borrow() {
                        shared.journal().write(Level::Error, "live_task_ended", &[]);
                    }
                    break;
                }
            }
        }
    }
    // a failure ends the others too: `start` begins again. At the shutdown they end by themselves.
    if !*shutdown.borrow() {
        tasks.abort_all();
    }
    while tasks.join_next().await.is_some() {}
}

/// How long the collector waits before it tries to start again: the state database may not be there yet, as `hs-live` restarted every
/// few seconds until it was.
const START_RETRY: Duration = Duration::from_secs(30);

/// Runs the collector with `settings` until the shutdown: it starts as soon as the tables and the store can be opened, and starts again
/// after a failure of one of its tasks.
pub async fn start(
    settings: Settings,
    host: Arc<Host>,
    journal: Journal,
    mut shutdown: watch::Receiver<bool>,
) {
    while !*shutdown.borrow() {
        if let Some(shared) = prepare(&settings, Arc::clone(&host), journal) {
            run(shared, shutdown.clone()).await;
        }
        if !topic::rest(START_RETRY, &mut shutdown).await {
            return;
        }
    }
}

/// Opens the store and reads the tables; None, with the reason in the journal, when the collector cannot start.
fn prepare(settings: &Settings, host: Arc<Host>, journal: Journal) -> Option<Arc<Shared>> {
    let settings = settings.clone();
    let loaded = topics::load(&settings.topics_file, &settings.collected_file);
    let table = match loaded {
        Ok(table) => table,
        Err(error) => {
            journal.write(
                Level::Error,
                "live_topics",
                &[("error", &error.to_string())],
            );
            return None;
        }
    };
    let store = LiveStore::open(&settings.database, Some(settings.web_socket.clone()));
    let store = match store {
        Ok(store) => store,
        Err(error) => {
            journal.write(Level::Error, "live_store", &[("error", &error.to_string())]);
            return None;
        }
    };
    let events = topics::load_event_topics(&settings.event_topics_file);
    let shared = Shared::new(settings, table, store, host, journal).with_events(events);
    for problem in &shared.table().problems {
        journal.write(Level::Warn, "live_topics", &[("problem", problem)]);
    }
    Some(Arc::new(shared))
}

#[cfg(test)]
mod tests;

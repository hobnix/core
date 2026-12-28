//! The extension packages in the collector (`rescan` and `SnapshotWatch` of `scripts/live-collect.py`): a task for each live read a
//! package declares, started and stopped as packages are switched on and off, and the snapshot files of their services as documents.
//! A read is `hs sys ext <package> ...` as every other one, so a package's program runs as the same user and with the same confinement.

use super::shared::Shared;
use super::topic;
use hobnix_core::db::live_store::Document;
use hobnix_core::jobs::now_whole_seconds;
use hobnix_core::live::extensions::{self, Extensions};
use hobnix_core::log::Level;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep};

/// Between two looks at the packages that are on (`RESCAN`).
const RESCAN: Duration = Duration::from_mins(1);
/// A look that a counter asked for is not sooner than this after the last one (`RESCAN_MIN`).
const RESCAN_MIN: Duration = Duration::from_secs(3);
/// Between two looks at the snapshot files (`SnapshotWatch.EVERY`).
const SNAPSHOT_EVERY: Duration = Duration::from_secs(2);

/// What the task keeps between two looks.
#[derive(Default)]
pub(super) struct State {
    found: Extensions,
    /// The running topic tasks: the sender of each one's stop.
    running: BTreeMap<String, watch::Sender<bool>>,
    tasks: JoinSet<()>,
    /// The snapshot topics of the last look.
    snapshots: BTreeSet<String>,
    said: BTreeSet<String>,
}

impl State {
    /// A journal line, once per distinct text (a look finds the same problem every minute).
    fn say(&mut self, shared: &Shared, problem: &str) {
        if self.said.insert(problem.to_string()) {
            shared
                .journal()
                .write(Level::Warn, "live_extensions", &[("problem", problem)]);
        }
    }
}

/// Removes the document of a topic that is gone, so that it is not served any more.
async fn forget(shared: &Arc<Shared>, name: String) {
    let writing = Arc::clone(shared);
    let done = tokio::task::spawn_blocking(move || {
        let mut store = writing.store();
        writing.books().forget(&name);
        store.delete(&name)
    })
    .await;
    if !matches!(done, Ok(Ok(()))) {
        shared.journal().write(Level::Warn, "live_delete_lost", &[]);
    }
}

/// One look at the packages: starts the topics that are new or changed and stops those that are gone. A list that cannot be had
/// leaves everything as it was.
pub(super) async fn rescan(shared: &Arc<Shared>, state: &mut State) {
    let host = Arc::clone(shared.host());
    let listed = tokio::task::spawn_blocking(move || host.scripts().extension_list()).await;
    let found = match listed {
        Ok(Some(text)) => extensions::parse(&text).map_err(|error| error.to_string()),
        _ => Err("the list of the extension packages could not be had".to_string()),
    };
    match found {
        Ok(found) => state.found = found,
        Err(problem) => return state.say(shared, &problem),
    }
    for problem in state.found.problems.clone() {
        state.say(shared, &problem);
    }
    let (gone, new) = shared.set_extensions(&state.found.topics);
    for name in gone {
        if let Some(stop) = state.running.remove(&name) {
            stop.send_replace(true);
        }
        shared
            .journal()
            .write(Level::Info, "live_topic_stopped", &[("topic", &name)]);
        forget(shared, name).await;
    }
    for topic in new {
        shared
            .journal()
            .write(Level::Info, "live_topic_started", &[("topic", &topic.name)]);
        let (stop, stopped) = watch::channel(false);
        state.running.insert(topic.name.clone(), stop);
        state
            .tasks
            .spawn(topic::run(Arc::clone(shared), topic, stopped));
    }
    for problem in shared.table().problems.clone() {
        state.say(shared, &problem);
    }
}

/// Writes one snapshot; true when it is new.
fn store_snapshot(shared: &Shared, name: &str, text: &str) -> hobnix_core::Result<bool> {
    let now = now_whole_seconds();
    let mut store = shared.store();
    if shared
        .books()
        .docs
        .get(name)
        .is_some_and(|old| old.payload == text && old.err.is_none())
    {
        return Ok(false);
    }
    let generation = store.put_snapshot(name, text, now)?;
    let mut books = shared.books();
    books.docs.insert(
        name.to_string(),
        Document {
            payload: text.to_string(),
            rc: 0,
            err: None,
            generation,
            updated: now,
            ts_err: None,
        },
    );
    books.counts.docs += 1;
    books.counts.bytes += i64::try_from(text.len()).unwrap_or(i64::MAX);
    Ok(true)
}

/// One look at the snapshot files: a changed one is stored, and one that is gone is deleted.
pub(super) async fn look(shared: &Arc<Shared>, state: &mut State) {
    let (reading, folders) = (Arc::clone(shared), state.found.snapshots.clone());
    let stored = tokio::task::spawn_blocking(move || {
        let mut seen = BTreeSet::new();
        let mut changed = Vec::new();
        for (name, text) in extensions::snapshots(&folders) {
            match store_snapshot(&reading, &name, &text) {
                Ok(true) => changed.push(name.clone()),
                Ok(false) => {}
                Err(error) => reading.journal().write(
                    Level::Warn,
                    "live_store_down",
                    &[("topic", &name), ("error", &error.to_string())],
                ),
            }
            seen.insert(name);
        }
        (seen, changed)
    })
    .await;
    let Ok((seen, changed)) = stored else {
        return;
    };
    for name in changed {
        shared.changed(&name);
    }
    for name in state.snapshots.difference(&seen) {
        forget(shared, name.clone()).await;
    }
    state.snapshots = seen;
}

/// Looks at the packages and their snapshots until the shutdown, then ends the topic tasks.
pub(super) async fn run(shared: Arc<Shared>, mut shutdown: watch::Receiver<bool>) {
    let mut state = State::default();
    let mut listed: Option<Instant> = None;
    let mut asked = false;
    while !*shutdown.borrow() {
        let age = listed.map(|at| at.elapsed());
        if age.is_none_or(|age| age >= RESCAN || (asked && age >= RESCAN_MIN)) {
            rescan(&shared, &mut state).await;
            listed = Some(Instant::now());
            asked = false;
        }
        look(&shared, &mut state).await;
        while state.tasks.try_join_next().is_some() {}
        tokio::select! {
            // cancel safe: `changed`, `notified` and `sleep` lose nothing when another branch wins
            changed = shutdown.changed() => {
                if changed.is_err() {
                    break;
                }
            }
            () = shared.rescan().notified() => asked = true,
            () = sleep(SNAPSHOT_EVERY) => {}
        }
    }
    for stop in state.running.values() {
        stop.send_replace(true);
    }
    while state.tasks.join_next().await.is_some() {}
}

//! The waves (`Collector.wave` and `waves`): when a topic got a new generation, the topics that need it are read once each, in
//! dependency order, so a page never shows a list that is older than the facts it was made from. Only a new generation spreads further.

use super::read::collect;
use super::shared::Shared;
use super::topic::rest;
use hobnix_core::live::topics::Topic;
use hobnix_core::log::Level;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// The wave task looks at least this often, as the Python thread does (a lost wake is caught here).
const LOOK: Duration = Duration::from_secs(1);

/// How long until a topic may be read again: its last read plus the gap, as the topic task has it.
fn until_due(shared: &Shared, topic: &Topic) -> Duration {
    let (took_ms, last) = {
        let books = shared.books();
        (
            books.took_ms.get(&topic.name).copied().unwrap_or(0),
            books.last_read.get(&topic.name).map(|(at, _)| *at),
        )
    };
    let gap = Duration::try_from_secs_f64(
        shared
            .settings()
            .pacing
            .gap(took_ms, shared.settings().pacing.min_gap),
    )
    .unwrap_or_default();
    last.map_or(Duration::ZERO, |at| {
        (at + gap).saturating_duration_since(Instant::now())
    })
}

/// One wave for the changed topics `roots`. False when the shutdown came during it.
pub(super) async fn wave(
    shared: &Arc<Shared>,
    roots: BTreeSet<String>,
    shutdown: &mut watch::Receiver<bool>,
) -> bool {
    let mut changed = roots.clone();
    let mut ran: Vec<&str> = Vec::new();
    let table = shared.table();
    for name in &table.order {
        let Some(topic) = table.topic(name) else {
            continue;
        };
        if !table
            .needs
            .get(name)
            .into_iter()
            .flatten()
            .any(|need| changed.contains(need))
            || shared.idle_now(topic)
        {
            continue;
        }
        if !rest(until_due(shared, topic), shutdown).await {
            return false;
        }
        ran.push(name);
        match collect(shared, topic).await {
            Ok(true) => {
                changed.insert(name.clone());
            }
            Ok(false) => {}
            Err(error) => {
                let text = error.to_string();
                shared
                    .journal()
                    .write(Level::Warn, "live_wave_stopped", &[("error", &text)]);
                return true;
            }
        }
    }
    let roots: Vec<&str> = roots.iter().map(String::as_str).collect();
    shared.journal().write(
        Level::Debug,
        "live_wave",
        &[("roots", &roots.join(",")), ("read", &ran.join(","))],
    );
    true
}

/// The one wave task: waits for a changed topic that others need, then runs a wave.
pub(super) async fn run(shared: Arc<Shared>, mut shutdown: watch::Receiver<bool>) {
    let wake = Arc::clone(shared.wave_wake());
    loop {
        tokio::select! {
            // cancel safe: `changed`, `notified` and `sleep` lose nothing when another branch wins
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return;
                }
            }
            () = wake.notified() => {}
            () = tokio::time::sleep(LOOK) => {}
        }
        let roots = shared.take_pending();
        if !roots.is_empty() && !wave(&shared, roots, &mut shutdown).await {
            return;
        }
    }
}

//! The task of one topic (`Collector.loop`): read it, wait its interval, and read it again; a refresh ends the wait early, but a topic
//! is not read again sooner than the gap after its last read, so a burst of refreshes is one read.

use super::read::collect;
use super::shared::Shared;
use hobnix_core::live::topics::Topic;
use hobnix_core::log::Level;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};

/// A database that cannot be written is tried again after this (`state.db down, retry in 5 s`).
const RETRY: Duration = Duration::from_secs(5);

/// How often a settling topic looks again whether a refresh by name shortened its wait.
const SETTLE_STEP: Duration = Duration::from_millis(250);

/// Waits for `time`; false when the shutdown came first.
pub(super) async fn rest(time: Duration, shutdown: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        // cancel safe: `changed` loses nothing when the sleep wins
        changed = shutdown.changed() => changed.is_ok() && !*shutdown.borrow(),
        () = sleep(time) => true,
    }
}

/// After a refresh: waits until the gap since the last read has passed. A refresh by name meanwhile ends the longer wait of the group
/// `any`. False when the shutdown came first.
async fn settle(shared: &Shared, topic: &Topic, shutdown: &mut watch::Receiver<bool>) -> bool {
    loop {
        let (soft, took_ms, last) = {
            let books = shared.books();
            (
                books.soft.contains(&topic.name),
                books.took_ms.get(&topic.name).copied().unwrap_or(0),
                books.last_read.get(&topic.name).map(|(at, _)| *at),
            )
        };
        let pacing = shared.settings().pacing;
        let base = if soft { pacing.any_gap } else { pacing.min_gap };
        let gap = Duration::try_from_secs_f64(pacing.gap(took_ms, base)).unwrap_or_default();
        let due = last.map_or(Instant::now(), |at| at + gap);
        let left = due.saturating_duration_since(Instant::now());
        if left.is_zero() {
            shared.books().soft.remove(&topic.name);
            return true;
        }
        if !rest(left.min(SETTLE_STEP), shutdown).await {
            return false;
        }
    }
}

/// Reads `topic` until the shutdown.
pub(super) async fn run(shared: Arc<Shared>, topic: Topic, mut shutdown: watch::Receiver<bool>) {
    let Some(wake) = shared.wake_of(&topic.name).map(Arc::clone) else {
        return;
    };
    loop {
        match collect(&shared, &topic).await {
            Ok(true) => shared.changed(&topic.name),
            Ok(false) => {}
            Err(error) => {
                shared.journal().write(
                    Level::Warn,
                    "live_store_down",
                    &[("topic", &topic.name), ("error", &error.to_string())],
                );
                if !rest(RETRY, &mut shutdown).await {
                    return;
                }
                continue;
            }
        }
        let standing = shared.standing(&topic);
        let wait = shared.settings().pacing.wait_for(&topic, standing);
        let wait = Duration::try_from_secs_f64(wait).unwrap_or(Duration::MAX);
        let woken = tokio::select! {
            // cancel safe: `changed`, `notified` and `sleep` lose nothing when another branch wins
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return;
                }
                false
            }
            () = wake.notified() => true,
            () = sleep(wait) => false,
        };
        if woken && !settle(&shared, &topic, &mut shutdown).await {
            return;
        }
        // refreshes that came during the wait are the same read
        timeout(Duration::ZERO, wake.notified())
            .await
            .unwrap_or_default();
    }
}

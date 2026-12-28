//! The refresh path (`Collector.listen` and `lease_round`): a hook counts a topic up in the table `topics`; a topic of this collector
//! whose counter moved is read again now. The leases of the web server (table `demand`) tell which demand topics an open page wants.

use super::shared::Shared;
use hobnix_core::jobs::now_whole_seconds;
use hobnix_core::live::rules::Request;
use hobnix_core::log::Level;
use std::sync::Arc;
use tokio::sync::watch;
use tokio::time::sleep;

/// D14: reads the leases; a demand topic that has one now and had none a moment ago is read at once. A table that cannot be read leaves the
/// leases as they were (they run out by their own time).
pub(super) async fn lease_round(shared: &Arc<Shared>) {
    let now = now_whole_seconds();
    let asking = Arc::clone(shared);
    let found = tokio::task::spawn_blocking(move || asking.store().demand(now)).await;
    let Ok(Ok(new)) = found else {
        return;
    };
    for name in shared.replace_leases(new, now) {
        shared.refresh(&Request::Topic(name), None);
    }
}

/// One look at the counters. Gives the topics woken.
pub(super) async fn look(shared: &Arc<Shared>) -> Vec<String> {
    let asking = Arc::clone(shared);
    // a database that cannot be read now is tried again next round
    let Ok(Ok(counters)) = tokio::task::spawn_blocking(move || asking.store().counters()).await
    else {
        return Vec::new();
    };
    lease_round(shared).await;
    let mut woken = Vec::new();
    for (name, seconds) in shared.advance_counters(&counters) {
        if shared.topic(&name).is_some() {
            let since = seconds.saturating_mul(1000);
            woken.extend(shared.refresh(&Request::Topic(name), Some(since)));
        } else if name.starts_with("ext-") {
            // a package was switched on a moment ago: the web interface asks for its topic
            shared.rescan().notify_one();
        }
    }
    woken
}

/// Looks at the counters every `HS_LIVE_WATCH` seconds until the shutdown.
pub(super) async fn run(shared: Arc<Shared>, mut shutdown: watch::Receiver<bool>) {
    loop {
        tokio::select! {
            // cancel safe: `changed` loses nothing when the sleep wins
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return;
                }
            }
            () = sleep(shared.settings().watch_every) => {}
        }
        let woken = look(&shared).await;
        if !woken.is_empty() {
            shared.journal().write(
                Level::Debug,
                "live_counters",
                &[("woken", &woken.join(","))],
            );
        }
    }
}

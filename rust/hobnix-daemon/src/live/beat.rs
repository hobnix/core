//! The heartbeat (`Collector.beat`): one row every few seconds, which the web interface reads to say `down` when it gets old.

use super::load;
use super::shared::Shared;
use hobnix_core::jobs::now_whole_seconds;
use hobnix_core::log::Level;
use std::sync::Arc;
use tokio::sync::watch;
use tokio::time::sleep;

/// The name of the heartbeat row, the one `hs-live` writes.
const NAME: &str = "hs-live";

/// One beat. Blocking: the store lock and the write.
fn write(shared: &Shared) -> hobnix_core::Result<()> {
    let (counts, read) = {
        let mut books = shared.books();
        books.counts.beats += 1;
        let read = books.last_read.values().map(|(_, epoch)| *epoch).max();
        (books.counts, read)
    };
    let every = i64::try_from(shared.settings().beat_every.as_secs()).unwrap_or(i64::MAX);
    shared.store().beat(
        NAME,
        every,
        shared.started(),
        now_whole_seconds(),
        counts,
        read,
    )?;
    // the file is no reason to hold the store: its lock is let go first
    load::write(shared);
    Ok(())
}

/// Beats until the shutdown. A failed write is said once until a beat succeeds again.
pub(super) async fn run(shared: Arc<Shared>, mut shutdown: watch::Receiver<bool>) {
    let mut said = false;
    loop {
        let beating = Arc::clone(&shared);
        match tokio::task::spawn_blocking(move || write(&beating)).await {
            Ok(Ok(())) => said = false,
            Ok(Err(error)) => {
                if !said {
                    let text = error.to_string();
                    shared
                        .journal()
                        .write(Level::Warn, "live_heartbeat", &[("error", &text)]);
                }
                said = true;
            }
            Err(_) => return,
        }
        tokio::select! {
            // cancel safe: `changed` loses nothing when the sleep wins
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return;
                }
            }
            () = sleep(shared.settings().beat_every) => {}
        }
    }
}

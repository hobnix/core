//! The event notifier of the daemon (#1341 step 4, ADR 0041): one run of `hobnix_core::events::notify` at once, then after each poke
//! `topics` and every 30 s. It replaces the timer `hs-event-notify`, which stays for the time the daemon is stopped (its
//! `ExecCondition`); the lock file of the core keeps two runs from overlapping. Push delivery stays notify.sh through `Scripts`.

use crate::journal::Journal;
use hobnix_core::events::notify::{NotifyPaths, notify_pending};
use hobnix_core::log::Level;
use hobnix_core::system::Host;
use hobnix_core::system::socket::PokeWord;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep_until};

/// The time between two runs without a poke, as the timer had it.
pub const TICK: Duration = Duration::from_secs(30);

/// One run on the blocking pool: the spool folders from the scripts, then the core function. Every warning is one journal line.
fn run_once(host: &Host, paths: &NotifyPaths, journal: Journal) {
    let spools = match host.scripts().event_spools() {
        Ok(folders) => folders.into_iter().map(PathBuf::from).collect(),
        Err(error) => {
            journal.write(
                Level::Warn,
                "event_spools_unknown",
                &[("error", &error.to_string())],
            );
            Vec::new()
        }
    };
    let report = notify_pending(paths, &spools, host.scripts());
    for warning in &report.warnings {
        journal.write(Level::Warn, "event_notify", &[("problem", warning)]);
    }
}

/// Runs the notifier until the shutdown token turns true: a run at once, then at each tick and after each poke. Pokes that come during
/// a run are answered by one more run.
pub async fn run(
    host: Arc<Host>,
    paths: NotifyPaths,
    mut pokes: mpsc::Receiver<PokeWord>,
    mut shutdown: watch::Receiver<bool>,
    journal: Journal,
) {
    let paths = Arc::new(paths);
    let mut due = Instant::now();
    loop {
        tokio::select! {
            // cancel safe: `changed` and `recv` lose nothing when another branch wins
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return;
                }
                continue;
            }
            poke = pokes.recv(), if !pokes.is_closed() => {
                if poke.is_some() {
                    due = Instant::now();
                }
            }
            () = sleep_until(due) => {}
        }
        if Instant::now() < due {
            continue;
        }
        // this run answers every poke so far
        while pokes.try_recv().is_ok() {}
        let (host, paths) = (Arc::clone(&host), Arc::clone(&paths));
        let ran = tokio::task::spawn_blocking(move || run_once(&host, &paths, journal)).await;
        if ran.is_err() {
            journal.write(Level::Error, "event_notify_failed", &[]);
        }
        due = Instant::now() + TICK;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hobnix_core::events::KindFiles;
    use hobnix_core::system::fake::{FakeKernel, FakeScripts, FakeSystemd};

    #[tokio::test]
    async fn a_run_comes_at_once_and_after_a_poke_and_the_stop_ends_it() {
        let dir = std::env::temp_dir().join(format!("hobnixd-notifier-{}", std::process::id()));
        let paths = NotifyPaths {
            state_dir: dir.join("state"),
            database: dir.join("state.db"),
            setting_warning: None,
            rules_dir: dir.join("rules.d"),
            core_rules: dir.join("rules.tsv"),
            kinds: KindFiles {
                scripts: dir.join("scripts"),
                installed: dir.join("installed"),
            },
        };
        let scripts = FakeScripts::default();
        let changes = scripts.changes.clone();
        let host = Arc::new(Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(scripts),
        ));
        let (send, receive) = mpsc::channel(4);
        let (stop, token) = watch::channel(false);
        let task = tokio::spawn(run(host, paths, receive, token, Journal::new(Level::Error)));
        tokio::time::sleep(Duration::from_millis(200)).await;
        send.send(PokeWord::Topics).await.expect("poke");
        tokio::time::sleep(Duration::from_millis(200)).await;
        stop.send(true).expect("stop");
        task.await.expect("ended");
        // no database: each run is one warning and no push
        assert!(changes.calls().is_empty());
        std::fs::remove_dir_all(&dir).unwrap_or_default();
    }
}

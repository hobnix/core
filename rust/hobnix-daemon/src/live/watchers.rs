//! The watchers of Docker and Incus (`DockerWatch` and `IncusWatch` of `scripts/live-collect.py`): each follows the event stream of its
//! program and asks for one refresh of the lists per burst of events. The poll of the topics stays the safety net. A stream that ends is
//! started again after a back-off; an outage is one journal line when it starts and one when it is over. With the capability off there is
//! no program. The Incus watcher also turns four facts into events of the log (`ct.created`, `ct.started`, `ct.stopped`, `ct.deleted`).

use super::read::capability_named;
use super::shared::Shared;
use super::stream::{Ended, Lines, follow};
use super::topic::rest;
use hobnix_core::live::events::{self, Limiter, Limits};
use hobnix_core::log::Level;
use hobnix_core::system::LineFollower;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// The waits before the next connection after failed ones (`BACKOFF`); the last one stays.
const BACKOFF: [u64; 6] = [1, 2, 5, 10, 30, 60];
/// How often a watcher looks again whether its capability came on.
const CAPABILITY_CHECK: Duration = Duration::from_mins(1);
/// Events waiting for the writer; more are dropped (the lists are refreshed anyway).
const WRITER_QUEUE: usize = 64;

/// Which program a watcher follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Docker,
    Incus,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Source::Docker => "docker",
            Source::Incus => "incus",
        }
    }

    /// The topics a burst asks for when no named event says otherwise.
    fn group(self) -> &'static str {
        match self {
            Source::Docker => "event:docker.changed",
            Source::Incus => "@instances",
        }
    }
}

/// One event for the log: kind, subject, text, payload.
type Entry = (String, String, String, String);

/// The handler of a Docker stream: every JSON line is a change.
struct DockerLines {
    shared: Arc<Shared>,
    down: Arc<AtomicBool>,
}

impl Lines for DockerLines {
    fn accept(&mut self, _line: &str) -> bool {
        true
    }

    fn flush(&mut self) {
        self.shared.refresh_word(Source::Docker.group(), None);
    }

    fn up(&mut self) {
        said_up(&self.shared, &self.down, Source::Docker);
    }
}

/// The handler of an Incus stream: only the changes of instances, and four of them also go to the event log.
struct IncusLines {
    shared: Arc<Shared>,
    down: Arc<AtomicBool>,
    limiter: Limiter,
    asked: BTreeSet<String>,
    writer: SyncSender<Entry>,
    began: Instant,
}

impl Lines for IncusLines {
    fn accept(&mut self, line: &str) -> bool {
        let Some(change) = events::parse_lifecycle(line) else {
            return false;
        };
        let Some(kind) = events::event_kind(&change.action) else {
            self.asked.insert(Source::Incus.group().to_string());
            return true;
        };
        self.asked.insert(format!("event:{kind}"));
        let admission =
            self.limiter
                .admit(kind, &change.instance, self.began.elapsed().as_secs_f64());
        if admission.skipped_before > 0 {
            self.shared.journal().write(
                Level::Info,
                "incus_events_not_recorded",
                &[("count", &admission.skipped_before.to_string())],
            );
        }
        if admission.write {
            let payload = serde_json::json!({
                "instance": change.instance,
                "project": change.project,
                "action": format!("instance-{}", change.action),
            });
            let entry = (
                kind.to_string(),
                change.instance.clone(),
                events::event_text(kind, &change.instance),
                payload.to_string(),
            );
            // a full queue loses the event, not the refresh
            self.writer.try_send(entry).unwrap_or_default();
        }
        true
    }

    fn flush(&mut self) {
        let asked = std::mem::take(&mut self.asked);
        let words: Vec<String> = if asked.is_empty() {
            vec![Source::Incus.group().to_string()]
        } else {
            asked.into_iter().collect()
        };
        for word in words {
            self.shared.refresh_word(&word, None);
        }
    }

    fn up(&mut self) {
        said_up(&self.shared, &self.down, Source::Incus);
    }
}

fn said_up(shared: &Shared, down: &AtomicBool, source: Source) {
    if down.swap(false, Ordering::Relaxed) {
        let line = format!("{} events back", source.name());
        shared
            .journal()
            .write(Level::Info, "live_watcher_up", &[("watcher", &line)]);
    }
}

/// The writer of the events of the log: its own thread, so that a slow database never holds the stream back. It ends when the sender is
/// dropped.
fn write_events(shared: &Arc<Shared>) -> SyncSender<Entry> {
    let (sender, queue) = sync_channel::<Entry>(WRITER_QUEUE);
    let (host, journal) = (Arc::clone(shared.host()), shared.journal());
    std::thread::spawn(move || {
        for (kind, subject, text, payload) in queue {
            let sent = host
                .scripts()
                .emit_event(&kind, &subject, &text, None, Some(&payload));
            if sent.is_err() {
                journal.write(Level::Warn, "live_event_lost", &[("kind", &kind)]);
            }
        }
    });
    sender
}

/// One connection, blocking: starts the program and follows it.
fn connect(
    shared: &Arc<Shared>,
    source: Source,
    down: &Arc<AtomicBool>,
    stop: &watch::Receiver<bool>,
    reconnected: bool,
) -> Ended {
    let started: Result<Box<dyn LineFollower>, _> = match source {
        Source::Docker => shared.host().incus().follow_docker(),
        Source::Incus => shared.host().incus().follow_lifecycle(),
    };
    let mut follower = match started {
        Ok(follower) => follower,
        Err(error) => {
            return Ended {
                up: false,
                reason: error.to_string(),
            };
        }
    };
    let (shared, down) = (Arc::clone(shared), Arc::clone(down));
    match source {
        Source::Docker => follow(
            follower.as_mut(),
            stop,
            &mut DockerLines { shared, down },
            reconnected,
        ),
        Source::Incus => {
            let writer = write_events(&shared);
            let mut lines = IncusLines {
                shared,
                down,
                limiter: Limiter::new(Limits::default()),
                asked: BTreeSet::new(),
                writer,
                began: Instant::now(),
            };
            follow(follower.as_mut(), stop, &mut lines, reconnected)
        }
    }
}

/// Follows `source` until the shutdown.
pub(super) async fn run(shared: Arc<Shared>, source: Source, mut shutdown: watch::Receiver<bool>) {
    let (down, mut ever_up, mut fails) = (Arc::new(AtomicBool::new(false)), false, 0_usize);
    while !*shutdown.borrow() {
        if !capability_named(&shared, source.name()).await {
            if !rest(CAPABILITY_CHECK, &mut shutdown).await {
                return;
            }
            continue;
        }
        // events before this connection were missed when an earlier one ran or failed
        let reconnected = ever_up || fails > 0;
        let (worker, flag, stop) = (Arc::clone(&shared), Arc::clone(&down), shutdown.clone());
        let ended = tokio::task::spawn_blocking(move || {
            connect(&worker, source, &flag, &stop, reconnected)
        })
        .await;
        let Ok(ended) = ended else {
            return;
        };
        if *shutdown.borrow() {
            return;
        }
        ever_up |= ended.up;
        if !down.swap(true, Ordering::Relaxed) {
            let line = format!(
                "{} events down ({}), retrying with back-off",
                source.name(),
                ended.reason
            );
            shared
                .journal()
                .write(Level::Warn, "live_watcher_down", &[("watcher", &line)]);
        }
        let wait = BACKOFF
            .get(fails.min(BACKOFF.len() - 1))
            .copied()
            .unwrap_or(60);
        if !rest(Duration::from_secs(wait), &mut shutdown).await {
            return;
        }
        fails += 1;
    }
}

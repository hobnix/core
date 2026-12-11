//! systemd's side of the unit (`Type=notify`, `WatchdogSec=60`, ADR 0041): `READY=1` once the actors run, then `WATCHDOG=1` at half
//! the interval systemd asks for, but only while the job monitor's last completed look is recent. A daemon whose looks stop (a hung
//! runtime or a look that never ends) stops feeding the watchdog, and systemd restarts it; the daemon keeps no state, so that is safe.
//! Outside such a unit nothing is sent.
//!
//! Two limits, each sized for what it watches. The beats come from a task of their own, so `WatchdogSec=60` only has to cover the
//! beat (every 30 s): a hung runtime is restarted within a minute. How long a look may take is the job of [`LOOK_AGE_LIMIT`]: a
//! slow look within [`LOOK_BUDGET`] keeps the beats going, and looks that truly stop end them, so systemd restarts the daemon at
//! most `LOOK_AGE_LIMIT` and `WatchdogSec` (4 min) after the last completed look.

use crate::monitor::{LOOK_BUDGET, Timing};
use hobnix_core::system::socket::notify_systemd;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{Instant, interval};

/// What the age limit allows beyond a tick and the longest look: the start of a look on the blocking pool, a late timer.
const MARGIN: Duration = Duration::from_secs(30);

/// The oldest a completed look may be for the watchdog to be fed: the next look starts at most one tick (30 s) after it and
/// completes at most [`LOOK_BUDGET`] (2 min) later, with a margin of 30 s: 3 min.
pub const LOOK_AGE_LIMIT: Duration = Timing::STANDARD
    .tick
    .saturating_add(LOOK_BUDGET)
    .saturating_add(MARGIN);

/// Whether the monitor's last completed look, at `last`, is recent enough at `now` to feed the watchdog.
pub fn looks_go_on(last: Instant, now: Instant) -> bool {
    now.saturating_duration_since(last) <= LOOK_AGE_LIMIT
}

/// Tells systemd the daemon is ready, then feeds its watchdog while the looks in `progress` go on, until the shutdown token turns
/// true. `socket` is `NOTIFY_SOCKET`, `every` systemd's `WATCHDOG_USEC`. Without a socket it only waits for the stop.
pub async fn run(
    socket: Option<String>,
    every: Option<Duration>,
    progress: watch::Receiver<Instant>,
    mut shutdown: watch::Receiver<bool>,
) {
    let Some(socket) = socket else {
        // an error is a dropped sender: the daemon stops anyway
        let _stopped = shutdown.wait_for(|stop| *stop).await.is_ok();
        return;
    };
    // best effort: a line that is lost is sent again at the next beat
    notify_systemd(&socket, "READY=1");
    let Some(every) = every else {
        let _stopped = shutdown.wait_for(|stop| *stop).await.is_ok();
        notify_systemd(&socket, "STOPPING=1");
        return;
    };
    let mut beat = interval(every / 2);
    loop {
        tokio::select! {
            // cancel safe: both lose nothing when the other wins
            _ = beat.tick() => {
                if looks_go_on(*progress.borrow(), Instant::now()) {
                    notify_systemd(&socket, "WATCHDOG=1");
                }
            }
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    notify_systemd(&socket, "STOPPING=1");
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixDatagram;

    #[test]
    fn only_a_recent_look_feeds_the_watchdog() {
        let start = Instant::now();
        assert_eq!(LOOK_AGE_LIMIT, Duration::from_mins(3));
        assert!(looks_go_on(start, start));
        // a slow look within the budget, one tick after the last: still fed
        let slowest = start + Timing::STANDARD.tick + LOOK_BUDGET;
        assert!(looks_go_on(start, slowest));
        assert!(looks_go_on(start, start + LOOK_AGE_LIMIT));
        assert!(!looks_go_on(
            start,
            start + LOOK_AGE_LIMIT + Duration::from_secs(1)
        ));
        // a look newer than the clock reading (taken just before) is recent
        assert!(looks_go_on(start + Duration::from_secs(1), start));
    }

    /// The lines systemd got within `wait`.
    fn received(socket: &UnixDatagram, wait: Duration) -> Vec<String> {
        socket.set_read_timeout(Some(wait)).unwrap();
        let mut lines = Vec::new();
        let mut buffer = [0; 64];
        while let Ok(length) = socket.recv(&mut buffer) {
            lines.push(String::from_utf8_lossy(&buffer[..length]).into_owned());
        }
        lines
    }

    #[tokio::test]
    async fn the_watchdog_is_fed_while_the_looks_go_on_and_not_after_they_stall() {
        let path = std::env::temp_dir().join(format!("hobnixd-watchdog-{}", std::process::id()));
        std::fs::remove_file(&path).unwrap_or_default();
        let systemd = UnixDatagram::bind(&path).unwrap();
        let (looked, progress) = watch::channel(Instant::now());
        let (stop, shutdown) = watch::channel(false);
        let socket = path.to_str().map(str::to_string);
        let task = tokio::spawn(run(
            socket,
            Some(Duration::from_millis(40)),
            progress,
            shutdown,
        ));
        tokio::time::sleep(Duration::from_millis(100)).await;
        let fed = received(&systemd, Duration::from_millis(10));
        assert_eq!(fed.first().map(String::as_str), Some("READY=1"));
        assert!(fed.iter().any(|line| line == "WATCHDOG=1"), "{fed:?}");
        // a look that took the whole budget, one tick after the last one: the beats go on
        let slow = Instant::now()
            .checked_sub(Timing::STANDARD.tick + LOOK_BUDGET)
            .unwrap();
        looked.send_replace(slow);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let fed_slow = received(&systemd, Duration::from_millis(10));
        assert!(
            fed_slow.iter().any(|line| line == "WATCHDOG=1"),
            "{fed_slow:?}"
        );
        // the monitor's last look is older than the limit: no more beats
        let stalled = Instant::now().checked_sub(LOOK_AGE_LIMIT * 2).unwrap();
        looked.send_replace(stalled);
        received(&systemd, Duration::from_millis(30));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            received(&systemd, Duration::from_millis(10)),
            Vec::<String>::new()
        );
        stop.send_replace(true);
        task.await.unwrap();
        assert_eq!(
            received(&systemd, Duration::from_millis(10)),
            ["STOPPING=1"]
        );
        std::fs::remove_file(&path).unwrap_or_default();
    }
}

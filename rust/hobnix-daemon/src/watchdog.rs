//! systemd's side of the unit (`Type=notify`, `WatchdogSec`, ADR 0041): `READY=1` once the actors run, then `WATCHDOG=1` at half the
//! interval systemd asks for. A daemon whose runtime hangs stops sending, and systemd restarts it. Outside such a unit nothing is sent.

use hobnix_core::system::socket::notify_systemd;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::interval;

/// Tells systemd the daemon is ready, then keeps its watchdog fed until the shutdown token turns true. `socket` is `NOTIFY_SOCKET`,
/// `every` systemd's `WATCHDOG_USEC`. Without a socket it only waits for the stop.
pub async fn run(
    socket: Option<String>,
    every: Option<Duration>,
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
                notify_systemd(&socket, "WATCHDOG=1");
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

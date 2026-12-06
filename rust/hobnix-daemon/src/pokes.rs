//! The poke socket of the daemon (ADR 0041): a datagram `jobs` or `topics` wakes the actor that reads it again. The socket is bound and
//! read through `hobnix_core::system::socket` on the blocking pool; a word outside the list is dropped and counted in one journal line
//! per minute. A poke never carries data, and a lost one is caught by the periodic look.

use crate::journal::Journal;
use hobnix_core::log::Level;
use hobnix_core::system::socket::{PokeSocket, PokeWord, Received};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

/// How long one receive waits, so that a stop is seen within it.
const RECEIVE_WAIT: Duration = Duration::from_secs(1);
/// At most one line about dropped datagrams in this time.
const DROPPED_LINE_EVERY: Duration = Duration::from_mins(1);

/// Receives pokes at `path` and hands each `jobs` to `jobs` and each `topics` to `topics` (the event notifier, when it runs) until the shutdown token turns true. A full queue loses the poke: a look
/// is pending then anyway. When the socket cannot be bound, one warning says so and the task waits for the stop: the monitor's ticks
/// still run, and nothing else depends on the socket.
pub async fn run(
    path: PathBuf,
    jobs: mpsc::Sender<PokeWord>,
    topics: Option<mpsc::Sender<PokeWord>>,
    mut shutdown: watch::Receiver<bool>,
    journal: Journal,
) {
    let stop = shutdown.clone();
    let socket = tokio::task::spawn_blocking(move || PokeSocket::bind(&path, RECEIVE_WAIT)).await;
    let socket = match socket {
        Ok(Ok(socket)) => socket,
        Ok(Err(error)) => {
            journal.write(
                Level::Warn,
                "poke_socket_unbound",
                &[("error", &error.to_string())],
            );
            // an error here is a dropped sender: the daemon stops anyway
            let _stopped = shutdown.wait_for(|stopping| *stopping).await.is_ok();
            return;
        }
        Err(_) => return,
    };
    // the loop ends at the stop or when the monitor is gone; the supervisor waits for it with its deadline
    tokio::task::spawn_blocking(move || receive(&socket, &jobs, topics.as_ref(), &stop, journal))
        .await
        .unwrap_or_default();
}

/// The blocking loop of [`run`].
fn receive(
    socket: &PokeSocket,
    jobs: &mpsc::Sender<PokeWord>,
    topics: Option<&mpsc::Sender<PokeWord>>,
    stop: &watch::Receiver<bool>,
    journal: Journal,
) {
    let mut dropped = 0_u64;
    let mut line_at = Instant::now();
    while !*stop.borrow() && !jobs.is_closed() {
        match socket.receive() {
            Ok(Received::Word(PokeWord::Jobs)) => {
                // full: a look is pending anyway; closed: the loop ends at its check
                jobs.try_send(PokeWord::Jobs).unwrap_or_default();
            }
            Ok(Received::Word(PokeWord::Topics)) => {
                // full: a run is pending anyway
                if let Some(topics) = topics {
                    topics.try_send(PokeWord::Topics).unwrap_or_default();
                }
            }
            Ok(Received::Nothing) => {}
            Ok(Received::Dropped) => dropped += 1,
            Err(error) => {
                journal.write(
                    Level::Warn,
                    "poke_socket_failed",
                    &[("error", &error.to_string())],
                );
                std::thread::sleep(RECEIVE_WAIT);
            }
        }
        if dropped > 0 && line_at.elapsed() >= DROPPED_LINE_EVERY {
            journal.write(
                Level::Warn,
                "pokes_dropped",
                &[("count", &dropped.to_string())],
            );
            dropped = 0;
            line_at = Instant::now();
        }
    }
}

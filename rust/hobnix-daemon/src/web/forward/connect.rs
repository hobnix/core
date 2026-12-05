//! The connect to the socket of `web-serve.py`. `system::socket::connect` blocks while the socket's listen queue is full (a hung
//! `web-serve.py`), and a thread in a blocking connect cannot be stopped. So only a few connects wait at once: a request that finds
//! them all busy waits for a turn within the same time limit and then gets the 502. No more threads than that pile up, and when
//! `web-serve.py` comes back, no more queued connects reach it at once.

use super::Away;
use hobnix_core::system::socket;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UnixStream;
use tokio::sync::Semaphore;
use tokio::time::timeout;

/// How long a request waits for its turn and the connect together.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How many connects may wait in their threads at once.
const CONNECTS_AT_ONCE: usize = 8;

/// The blocking connect: `system::socket::connect`, or a stand-in in tests.
type Connector = fn(&Path) -> io::Result<std::os::unix::net::UnixStream>;

/// The connects to the socket, a few at a time.
#[derive(Debug, Clone)]
pub(super) struct Connect {
    connector: Connector,
    deadline: Duration,
    turns: Arc<Semaphore>,
}

impl Connect {
    /// Connects through `system::socket::connect`.
    pub(super) fn new() -> Connect {
        Connect::with(socket::connect, CONNECT_TIMEOUT, CONNECTS_AT_ONCE)
    }

    fn with(connector: Connector, deadline: Duration, at_once: usize) -> Connect {
        Connect {
            connector,
            deadline,
            turns: Arc::new(Semaphore::new(at_once)),
        }
    }

    /// A connection to `path`, or why there is none. After the time limit the request gives up; a connect still waiting keeps its turn
    /// until it returns, and the connection it may then get is closed at once.
    pub(super) async fn to(&self, path: &Path) -> Result<UnixStream, Away> {
        let turns = Arc::clone(&self.turns);
        let connector = self.connector;
        let path = path.to_path_buf();
        let work = async move {
            // the semaphore is never closed
            let turn = turns
                .acquire_owned()
                .await
                .map_err(|_closed| Away::Stopping)?;
            let blocking = tokio::task::spawn_blocking(move || {
                let stream = connector(&path);
                drop(turn);
                stream
            });
            blocking
                .await
                .map_err(|error| Away::Connect(io::Error::other(error)))?
                .map_err(Away::Connect)
        };
        let stream = match timeout(self.deadline, work).await {
            Ok(stream) => stream?,
            Err(_elapsed) => return Err(Away::ConnectTimeout),
        };
        stream.set_nonblocking(true).map_err(Away::Connect)?;
        UnixStream::from_std(stream).map_err(Away::Connect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    static STARTED: AtomicUsize = AtomicUsize::new(0);

    /// A connect to a `web-serve.py` that never accepts.
    fn hung(_path: &Path) -> io::Result<std::os::unix::net::UnixStream> {
        STARTED.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(500));
        Err(io::Error::from(io::ErrorKind::WouldBlock))
    }

    #[tokio::test]
    async fn a_hung_backend_holds_only_a_few_threads_and_every_request_gets_its_answer() {
        let connect = Connect::with(hung, Duration::from_millis(50), 2);
        let begun = Instant::now();
        let mut requests = tokio::task::JoinSet::new();
        for _ in 0..10 {
            let connect = connect.clone();
            requests.spawn(async move { connect.to(Path::new("/nonexistent/legacy.sock")).await });
        }
        while let Some(answer) = requests.join_next().await {
            assert!(matches!(answer.unwrap(), Err(Away::ConnectTimeout)));
        }
        assert!(begun.elapsed() < Duration::from_millis(400));
        assert_eq!(STARTED.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn no_socket_is_a_connect_error() {
        let connect = Connect::new();
        let refused = connect.to(Path::new("/nonexistent/legacy.sock")).await;
        assert!(matches!(refused, Err(Away::Connect(_))));
    }
}

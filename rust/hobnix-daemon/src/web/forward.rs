//! Forwarding to `web-serve.py` on its Unix socket (ADR 0037 rule 2): method, request target and headers as they came (`Host` and
//! `Origin` unchanged, the forwarded headers of rule 3 replaced), bodies streamed in both directions without buffering (server-sent
//! events arrive frame by frame), and an `Upgrade` (the browser terminal, the VM console) handed through as raw bytes. One connection
//! to the socket per request. No body limit is added here: `web-serve.py` keeps its own.

use super::client::Client;
use super::reply::{self, Body};
use crate::journal::Journal;
use hobnix_core::log::Level;
use hobnix_core::system::socket;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::client::conn::http1;
use hyper::header::UPGRADE;
use hyper::upgrade::OnUpgrade;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

/// How long the connect to the socket may take (it waits only while the listener's queue is full).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long `web-serve.py` may take before the head of its answer: longer than its slowest request, the unlock (180 s). The body of an
/// answer has no limit: a stream lasts as long as the browser keeps it.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(300);

/// Work that outlives the request's handler: the connection to the socket while the body streams, and the byte copy of an upgrade.
/// The listener owns it (listen.rs), so that every task has an owner.
pub(crate) type Task = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Where requests go, and who runs the work that outlives a handler.
#[derive(Debug, Clone)]
pub(crate) struct Upstream {
    /// The socket of `web-serve.py`.
    pub(crate) socket: PathBuf,
    /// The inbox of the listener for [`Task`]s.
    pub(crate) tasks: mpsc::Sender<Task>,
    /// The journal.
    pub(crate) journal: Journal,
}

/// Why a request could not be forwarded; each becomes the 502 of [`reply::BACKEND_AWAY`].
#[derive(Debug)]
enum Away {
    /// No connection to the socket.
    Connect(std::io::Error),
    /// The connect did not end in time.
    ConnectTimeout,
    /// HTTP on the socket failed.
    Http(hyper::Error),
    /// No answer in time.
    AnswerTimeout,
    /// The listener stops; it takes no more work.
    Stopping,
}

impl Away {
    fn text(&self) -> String {
        match self {
            Away::Connect(error) => format!("connect: {error}"),
            Away::ConnectTimeout => "connect: no answer in time".to_string(),
            Away::Http(error) => format!("http: {error}"),
            Away::AnswerTimeout => "no answer in time".to_string(),
            Away::Stopping => "stopping".to_string(),
        }
    }
}

impl Upstream {
    /// Forwards `request` of `client` and gives the answer of `web-serve.py`, or the 502 when it cannot be reached. `id` names the request
    /// in the journal; no header, cookie or body is logged.
    pub(crate) async fn forward(
        &self,
        mut request: Request<Incoming>,
        client: &Client,
        id: u64,
    ) -> Response<Body> {
        let downstream = request
            .headers()
            .contains_key(UPGRADE)
            .then(|| hyper::upgrade::on(&mut request));
        client.mark(request.headers_mut());
        match self.exchange(request, downstream).await {
            Ok(answer) => answer,
            Err(away) => {
                self.journal.write(
                    Level::Warn,
                    "backend_away",
                    &[("request", &id.to_string()), ("error", &away.text())],
                );
                reply::json(
                    StatusCode::BAD_GATEWAY,
                    reply::BACKEND_AWAY,
                    client.is_https,
                )
            }
        }
    }

    async fn exchange(
        &self,
        request: Request<Incoming>,
        downstream: Option<OnUpgrade>,
    ) -> Result<Response<Body>, Away> {
        let stream = self.connect().await?;
        let (mut sender, connection) = http1::Builder::new()
            .handshake(TokioIo::new(stream))
            .await
            .map_err(Away::Http)?;
        let journal = self.journal;
        self.submit(Box::pin(async move {
            if let Err(error) = connection.with_upgrades().await {
                // a browser that leaves early ends the connection this way; nothing to do but say so
                journal.write(
                    Level::Debug,
                    "backend_connection",
                    &[("error", &error.to_string())],
                );
            }
        }))
        .await?;
        let mut answer = match timeout(ANSWER_TIMEOUT, sender.send_request(request)).await {
            Ok(answer) => answer.map_err(Away::Http)?,
            Err(_elapsed) => return Err(Away::AnswerTimeout),
        };
        if answer.status() == StatusCode::SWITCHING_PROTOCOLS
            && let Some(downstream) = downstream
        {
            let upstream = hyper::upgrade::on(&mut answer);
            self.submit(Box::pin(tunnel(downstream, upstream, journal)))
                .await?;
        }
        Ok(answer.map(BodyExt::boxed))
    }

    async fn connect(&self) -> Result<UnixStream, Away> {
        let path = self.socket.clone();
        let blocking = tokio::task::spawn_blocking(move || socket::connect(&path));
        let joined = match timeout(CONNECT_TIMEOUT, blocking).await {
            Ok(joined) => joined,
            Err(_elapsed) => return Err(Away::ConnectTimeout),
        };
        let stream = joined
            .map_err(|error| Away::Connect(std::io::Error::other(error)))?
            .map_err(Away::Connect)?;
        stream.set_nonblocking(true).map_err(Away::Connect)?;
        UnixStream::from_std(stream).map_err(Away::Connect)
    }

    async fn submit(&self, task: Task) -> Result<(), Away> {
        self.tasks.send(task).await.map_err(|refused| {
            // the task is dropped with the error: its connection closes, which is what a stop means
            drop(refused);
            Away::Stopping
        })
    }
}

/// Copies bytes both ways between the browser and `web-serve.py` once both sides switched protocols, until either closes.
async fn tunnel(downstream: OnUpgrade, upstream: OnUpgrade, journal: Journal) {
    let (downstream, upstream) = tokio::join!(downstream, upstream);
    let (mut browser, mut backend) = match (downstream, upstream) {
        (Ok(browser), Ok(backend)) => (TokioIo::new(browser), TokioIo::new(backend)),
        (Err(error), _) | (_, Err(error)) => {
            journal.write(
                Level::Debug,
                "upgrade_failed",
                &[("error", &error.to_string())],
            );
            return;
        }
    };
    if let Err(error) = tokio::io::copy_bidirectional(&mut browser, &mut backend).await {
        journal.write(
            Level::Debug,
            "upgrade_ended",
            &[("error", &error.to_string())],
        );
    }
}

#[cfg(test)]
mod tests;

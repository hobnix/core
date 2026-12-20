//! The web port: one task accepts connections and owns every task that serves them (docs/CODE-PRACTICES.md "Every long-lived task
//! has an owner"). A stop lets the requests in flight end for a short while, then aborts the rest (a stream never ends by itself).

use super::changes::{self, Changes};
use super::client::{Client, Proxies};
use super::events::{self, Events};
use super::forward::{Task, Upstream};
use super::host::HostNames;
use super::live;
use super::reads::{self, Reads};
use super::reply::{self, Body};
use super::rest::{self, Rest};
use super::signin::{self, Signin};
use super::skeleton::{self, Skeleton};
use super::streams::{self, Streams};
use super::terminal;
use super::terminal_ws::{self, TerminalWs};
use super::text::header_text;
use crate::journal::Journal;
use hobnix_core::log::Level;
use hyper::body::Incoming;
use hyper::header::HOST;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinError, JoinSet};

/// How long a client may take to send the head of a request (also the idle time of a kept-alive connection).
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);

/// The read buffer of a connection, which bounds the request head: hyper answers 431 when the buffer holds this much of a head that is
/// not finished yet, so a head of twice this size never passes. A smaller one that is still too long is forwarded, and web-serve.py
/// answers its own 431 (it refuses a header line over 64 KiB).
pub(crate) const HEAD_LIMIT: usize = 64 * 1024;

/// The most header lines of a request, as Python's `http.client` (`_MAXHEADERS`).
const HEADER_COUNT_LIMIT: usize = 100;

/// The inbox of the listener for tasks that outlive a handler.
const TASK_INBOX: usize = 64;

/// After a stop, how long the requests in flight may take (the supervisor aborts at 10 s).
const DRAIN_DEADLINE: Duration = Duration::from_secs(5);

/// After a failed accept (no file descriptors left), how long the listener waits before the next one.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// What every request needs, read once at start.
#[derive(Debug)]
pub(crate) struct Context {
    /// The rules of the client address and HTTPS.
    pub(crate) proxies: Proxies,
    /// The names of the Host check.
    pub(crate) names: HostNames,
    /// The journal.
    pub(crate) journal: Journal,
    /// The socket of `web-serve.py`.
    pub(crate) legacy_socket: std::path::PathBuf,
    /// The skeleton group when Rust serves it; None forwards it.
    skeleton: Option<Skeleton>,
    /// The sign-in group when Rust serves it; None forwards it.
    signin: Option<Signin>,
    /// The reads group when Rust serves it; None forwards it.
    reads: Option<Reads>,
    /// The changes group when Rust serves it; None forwards it.
    changes: Option<Changes>,
    /// The event stream and the live posts when Rust serves them; None forwards them.
    events: Option<Events>,
    /// The job, log and network map streams when Rust serves them; None forwards them.
    streams: Option<Streams>,
    /// The small routes that are left when Rust serves them; None forwards them.
    rest: Option<Rest>,
    /// The number of the next request, for the journal.
    next_id: AtomicU64,
}

impl Context {
    /// A context; the request numbers start at 1.
    pub(crate) fn new(
        proxies: Proxies,
        names: HostNames,
        journal: Journal,
        legacy_socket: std::path::PathBuf,
    ) -> Context {
        Context {
            proxies,
            names,
            journal,
            legacy_socket,
            skeleton: None,
            signin: None,
            reads: None,
            changes: None,
            events: None,
            streams: None,
            rest: None,
            next_id: AtomicU64::new(1),
        }
    }

    /// The context with the events group served by Rust.
    pub(crate) fn with_events(self, events: Events) -> Context {
        Context {
            events: Some(events),
            ..self
        }
    }

    /// The context with the rest group served by Rust.
    pub(crate) fn with_rest(self, rest: Rest) -> Context {
        Context {
            rest: Some(rest),
            ..self
        }
    }

    /// The context with the streams group served by Rust.
    pub(crate) fn with_streams(self, streams: Streams) -> Context {
        Context {
            streams: Some(streams),
            ..self
        }
    }

    /// The context with the changes group served by Rust.
    pub(crate) fn with_changes(self, changes: Changes) -> Context {
        Context {
            changes: Some(changes),
            ..self
        }
    }

    /// The context with the reads group served by Rust.
    pub(crate) fn with_reads(self, reads: Reads) -> Context {
        Context {
            reads: Some(reads),
            ..self
        }
    }

    /// The context with the sign-in group served by Rust.
    pub(crate) fn with_signin(self, signin: Signin) -> Context {
        Context {
            signin: Some(signin),
            ..self
        }
    }

    /// The context with the skeleton group served by Rust.
    pub(crate) fn with_skeleton(self, skeleton: Skeleton) -> Context {
        Context {
            skeleton: Some(skeleton),
            ..self
        }
    }
}

/// Serves `listener` until `shutdown` turns true.
pub(crate) async fn serve(
    listener: TcpListener,
    context: Arc<Context>,
    mut shutdown: watch::Receiver<bool>,
) {
    let (inbox, mut work) = mpsc::channel::<Task>(TASK_INBOX);
    let upstream = Upstream::new(context.legacy_socket.clone(), inbox, context.journal);
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            // cancel safe: a change that is not seen stays marked
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            // cancel safe (tokio's `TcpListener::accept`)
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    let connection = connection(stream, peer, Arc::clone(&context), upstream.clone(), shutdown.clone());
                    tasks.spawn(connection);
                }
                Err(error) => {
                    context.journal.write(Level::Warn, "accept_failed", &[("error", &error.to_string())]);
                    tokio::time::sleep(ACCEPT_PAUSE).await;
                }
            },
            // cancel safe (`mpsc::Receiver::recv`)
            Some(task) = work.recv() => {
                tasks.spawn(task);
            }
            // cancel safe (`JoinSet::join_next`)
            Some(joined) = tasks.join_next() => ended(context.journal, joined),
        }
    }
    drop(listener);
    drop(upstream);
    let deadline = tokio::time::sleep(DRAIN_DEADLINE);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            () = &mut deadline => break,
            Some(task) = work.recv() => {
                tasks.spawn(task);
            }
            joined = tasks.join_next() => match joined {
                Some(joined) => ended(context.journal, joined),
                None => break,
            },
        }
    }
    tasks.shutdown().await;
}

/// A task that panicked is a bug, but one connection's: the others go on.
fn ended(journal: Journal, joined: Result<(), JoinError>) {
    if let Err(error) = joined
        && error.is_panic()
    {
        journal.write(
            Level::Error,
            "connection_panicked",
            &[("error", &error.to_string())],
        );
    }
}

/// One TCP connection: HTTP/1 with upgrades, until the client closes or the stop.
async fn connection(
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    peer: SocketAddr,
    context: Arc<Context>,
    upstream: Upstream,
    mut shutdown: watch::Receiver<bool>,
) {
    let journal = context.journal;
    let service = service_fn(move |request| {
        let context = Arc::clone(&context);
        let upstream = upstream.clone();
        async move { Ok::<_, Infallible>(handle(request, peer, &context, &upstream).await) }
    });
    let served = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEAD_TIMEOUT)
        .max_buf_size(HEAD_LIMIT)
        .max_headers(HEADER_COUNT_LIMIT)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades();
    tokio::pin!(served);
    let result = tokio::select! {
        result = served.as_mut() => result,
        // cancel safe (`watch::Receiver::changed`); the connection is not lost: it ends after the request in flight
        _ = shutdown.changed() => {
            served.as_mut().graceful_shutdown();
            served.await
        }
    };
    if let Err(error) = result {
        journal.write(
            Level::Debug,
            "connection_ended",
            &[("error", &error.to_string())],
        );
    }
}

/// The Host check of web-serve.py's `do_GET` and `do_POST` (HEAD is GET there). It has no other `do_` method, so `http.server` answers
/// every other method 501 before any handler runs; forwarding them gives that answer unchanged.
fn is_host_checked(method: &Method) -> bool {
    [Method::GET, Method::HEAD, Method::POST].contains(method)
}

/// The streams group: the follow streams and the ticket of the terminal. The request comes back when this group does not answer it.
async fn follow(
    request: Request<Incoming>,
    client: &Client,
    context: &Context,
    id: u64,
) -> Result<Response<Body>, Request<Incoming>> {
    if let Some(group) = &context.rest
        && let Some(verb) = rest::verb(&request)
    {
        return Ok(rest::serve(verb, request, client, group, context.journal, id).await);
    }
    let Some(group) = &context.streams else {
        return Err(request);
    };
    if terminal_ws::is_terminal_ws(&request) {
        let group = TerminalWs {
            daemon_socket: group.daemon_socket.clone(),
        };
        return Ok(terminal_ws::serve(request, client, &group, context.journal, id).await);
    }
    if terminal::is_ticket(&request) {
        let changes = Changes {
            daemon_socket: group.daemon_socket.clone(),
        };
        return Ok(terminal::serve(request, client, &changes, context.journal, id).await);
    }
    match streams::route(&request) {
        Some(route) => {
            Ok(streams::serve(route, &request, client, group, context.journal, id).await)
        }
        None => Err(request),
    }
}

/// One request: refused by the Host check, answered by the skeleton group when Rust serves it, or forwarded.
async fn handle(
    request: Request<Incoming>,
    peer: SocketAddr,
    context: &Context,
    upstream: &Upstream,
) -> Response<Body> {
    let id = context.next_id.fetch_add(1, Ordering::Relaxed);
    let client = Client::of(peer, request.headers(), context.proxies);
    if is_host_checked(request.method()) {
        let host = header_text(request.headers(), HOST);
        if !context.names.is_ours(&host, context.proxies.is_secure) {
            let shown: String = host.chars().take(100).collect();
            context.journal.write(
                Level::Warn,
                "host_refused",
                &[("request", &id.to_string()), ("host", &shown)],
            );
            return reply::json(
                StatusCode::MISDIRECTED_REQUEST,
                reply::UNKNOWN_HOST,
                client.is_https,
            );
        }
    }
    if let Some(skeleton) = &context.skeleton
        && let Some(route) = skeleton::route(&request)
    {
        return skeleton::serve(route, &request, &client, skeleton, context.journal, id).await;
    }
    if let Some(reads) = &context.reads
        && reads::is_read(&request)
    {
        return reads::serve(&request, &client, reads, context.journal, id).await;
    }
    if let Some(group) = &context.events {
        if events::is_stream(&request) {
            return events::serve(&request, &client, group, context.journal, id).await;
        }
        if let Some(verb) = live::verb(&request) {
            let changes = Changes {
                daemon_socket: group.daemon_socket.clone(),
            };
            return live::serve(verb, request, &client, &changes, context.journal, id).await;
        }
    }
    let request = match follow(request, &client, context, id).await {
        Ok(response) => return response,
        Err(request) => request,
    };
    if let Some(changes) = &context.changes
        && let Some(verb) = changes::verb(&request)
    {
        return changes::serve(verb, request, &client, changes, context.journal, id).await;
    }
    if let Some(signin) = &context.signin {
        if let Some(route) = signin::route(&request) {
            return signin::serve(route, request, &client, signin, context.journal, id).await;
        }
        signin::touch(signin, &request, context.journal);
    }
    upstream.forward(request, &client, id).await
}

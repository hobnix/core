//! The listener of the web socket: the uid check on every accept, at most [`MAX_CONNECTIONS`] at once, and one exchange per connection
//! on the blocking pool (the lines are read with the std codec of `hobnix_core::api::socket`, and `facts` may run a program).

mod build;
mod deadline;
mod lines;
mod stream;
mod terminal;

use super::auth::Signin;
use super::changes::ChangeStore;
use super::events::{self, EventHub};
use super::facts::Facts;
use super::live::LiveStore;
use super::page::PagePlaces;
use super::peer::{WebUser, find_user};
use super::reads::ReadStore;
use super::streams::{JobStreams, LogStreams, NetmapStreams};
use super::terminal::relay::Relay;
use super::terminal::{Tickets, now, terminal_ticket};
use super::{Settings, WEB_USER};
use crate::journal::Journal;
use build::exchange_of;
use deadline::Deadline;
use hobnix_core::api::socket::{DAEMON_DISABLED, Hello, MAX_REQUEST_LINE, Reply, Request};
use hobnix_core::log::Level;
use hobnix_core::system::Host;
use hobnix_core::system::socket::bind_group_listener;
use lines::{Refusal, receive, receive_within, send, too_long};
use std::io::{self, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::net::UnixListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinSet;

/// Connections served at once; one more is closed at once (threat 7 of the #1429 spec).
pub const MAX_CONNECTIONS: usize = 64;

/// How long one line of the web role may take in all to come or to go, however slowly its bytes drip (threat 7 of the #1429 spec).
const LINE_WAIT: Duration = Duration::from_secs(10);

/// How long the loop waits after a failed accept (no file handles left, say).
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// What the socket answers: `page`, `facts` and the session operations.
#[derive(Debug)]
pub struct Exchange {
    page: PagePlaces,
    facts: Facts,
    signin: Option<Signin>,
    reads: Option<ReadStore>,
    changes: Option<ChangeStore>,
    live: Option<LiveStore>,
    events: Option<Arc<EventHub>>,
    jobs: Option<JobStreams>,
    logs: Option<LogStreams>,
    netmap: Option<NetmapStreams>,
    terminal: Option<Arc<Tickets>>,
    relay: Option<Relay>,
    line_wait: Duration,
}

impl Exchange {
    /// Answers from `page` and `facts`.
    pub fn new(page: PagePlaces, facts: Facts) -> Exchange {
        Exchange {
            page,
            facts,
            signin: None,
            reads: None,
            changes: None,
            live: None,
            events: None,
            jobs: None,
            logs: None,
            netmap: None,
            terminal: None,
            relay: None,
            line_wait: LINE_WAIT,
        }
    }

    /// The same answering the session operations with `signin` (None: they are refused with `daemon.disabled`).
    #[must_use]
    pub fn with_signin(mut self, signin: Option<Signin>) -> Exchange {
        self.signin = signin;
        self
    }

    /// The same answering `read` with `reads` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_reads(mut self, reads: Option<ReadStore>) -> Exchange {
        self.reads = reads;
        self
    }

    /// The same answering `plan` and `start` with `changes` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_changes(mut self, changes: Option<ChangeStore>) -> Exchange {
        self.changes = changes;
        self
    }

    /// The same answering the live-state lines with `live` (None: refused with `daemon.disabled`).
    #[must_use]
    pub fn with_live(mut self, live: Option<LiveStore>) -> Exchange {
        self.live = live;
        self
    }

    /// The same with `wait` for each line instead of 10 s, for a test.
    #[must_use]
    pub fn with_line_wait(mut self, wait: Duration) -> Exchange {
        self.line_wait = wait;
        self
    }

    /// The reply to `request`.
    fn answer(&self, request: Request) -> Reply {
        // the types of the protocol always turn into JSON; a null would only make the web role use its defaults
        let value = match request {
            Request::Page => serde_json::to_value(self.page.values()),
            Request::Facts => serde_json::to_value(self.facts.get(self.page.is_locked())),
            Request::Signin(request) => match &self.signin {
                Some(signin) => serde_json::to_value(signin.answer(request)),
                None => return disabled(),
            },
            Request::Auth(request) => match &self.signin {
                Some(signin) => serde_json::to_value(signin.check(&request)),
                None => return disabled(),
            },
            Request::Read(request) => match (&self.signin, &self.reads) {
                (Some(signin), Some(reads)) => serde_json::to_value(reads.answer(signin, &request)),
                _ => return disabled(),
            },
            Request::Plan(request) => match (&self.signin, &self.changes) {
                (Some(signin), Some(changes)) => {
                    serde_json::to_value(changes.plan(signin, &request))
                }
                _ => return disabled(),
            },
            Request::LiveRefresh(request) => match (&self.signin, &self.live) {
                (Some(signin), Some(live)) => serde_json::to_value(live.refresh(signin, &request)),
                _ => return disabled(),
            },
            Request::LiveSample(request) => match (&self.signin, &self.live) {
                (Some(signin), Some(live)) => serde_json::to_value(live.sample(signin, &request)),
                _ => return disabled(),
            },
            Request::EventsSubscribe(request) => match (&self.signin, &self.events) {
                (Some(signin), Some(hub)) => {
                    serde_json::to_value(events::subscribe(hub, signin, &request))
                }
                _ => return disabled(),
            },
            // a stream is many lines: `serve` writes it, never `answer`
            Request::Events(_)
            | Request::JobStream(_)
            | Request::LogStream(_)
            | Request::NetmapStream(_)
            | Request::TerminalOpen(_) => {
                return disabled();
            }
            Request::TerminalTicket(request) => match (&self.signin, &self.terminal) {
                (Some(signin), Some(tickets)) => {
                    serde_json::to_value(terminal_ticket(tickets, signin, &request, now()))
                }
                _ => return disabled(),
            },
            Request::Start(request) => match (&self.signin, &self.changes) {
                (Some(signin), Some(changes)) => {
                    serde_json::to_value(changes.start(signin, request))
                }
                _ => return disabled(),
            },
        };
        Reply::Ok {
            value: value.unwrap_or_default(),
        }
    }

    /// One connection: both hellos, one request, one reply. Gives the name of the operation that was answered.
    fn serve(&self, stream: &UnixStream) -> Result<&'static str, Refusal> {
        let mut connection = BufReader::new(Deadline::new(stream, self.line_wait));
        send(&mut connection, &Hello::new())?;
        let hello: Hello = receive(&mut connection)?;
        if let Err(reply) = hello.check() {
            send(&mut connection, &reply)?;
            return Err(Refusal::Protocol);
        }
        let request: Request = match receive_within(&mut connection, MAX_REQUEST_LINE) {
            Err(Refusal::TooLong) => {
                send(&mut connection, &too_long())?;
                return Err(Refusal::TooLong);
            }
            other => other?,
        };
        let op = request.operation();
        let request = match request {
            Request::Events(request) => {
                self.stream(&mut connection, &request)?;
                return Ok(op);
            }
            Request::JobStream(request) => {
                self.job_stream(&mut connection, &request)?;
                return Ok(op);
            }
            Request::LogStream(request) => {
                self.log_stream(&mut connection, &request)?;
                return Ok(op);
            }
            Request::NetmapStream(request) => {
                self.netmap_stream(&mut connection, &request)?;
                return Ok(op);
            }
            Request::TerminalOpen(request) => {
                self.terminal_open(&mut connection, stream, &request)?;
                return Ok(op);
            }
            other @ (Request::Page
            | Request::Facts
            | Request::Auth(_)
            | Request::Read(_)
            | Request::Plan(_)
            | Request::Start(_)
            | Request::LiveRefresh(_)
            | Request::LiveSample(_)
            | Request::EventsSubscribe(_)
            | Request::TerminalTicket(_)
            | Request::Signin(_)) => other,
        };
        send(&mut connection, &self.answer(request))?;
        Ok(op)
    }
}

/// The reply to a session or `auth` operation while `signin` is not in `webRustRoutes`.
fn disabled() -> Reply {
    Reply::Error {
        code: DAEMON_DISABLED.to_owned(),
        error: "signin is not in webRustRoutes".to_owned(),
    }
}

/// Opens the web socket of `settings` and answers until the shutdown token turns true. Without the account of the web role, or when
/// the socket cannot be bound, one warning says so and the task waits for the stop: the job monitor and the rest of the daemon run on,
/// and the web role answers without the daemon (`daemon.away`).
pub async fn run(
    settings: Settings,
    host: Host,
    mut shutdown: watch::Receiver<bool>,
    journal: Journal,
) {
    let path = settings.socket.clone();
    let bound = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let user = find_user(&settings.passwd, WEB_USER)
            .map_err(|error| format!("the account list cannot be read: {error}"))?
            .ok_or_else(|| format!("there is no account {WEB_USER}"))?;
        let listener =
            bind_group_listener(&settings.socket, user.gid).map_err(|error| error.to_string())?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        Ok((user, listener, exchange_of(settings, host, journal)))
    })
    .await;
    let started = match bound {
        Ok(Ok((user, listener, exchange))) => UnixListener::from_std(listener)
            .map(|listener| (user, listener, exchange))
            .map_err(|error| error.to_string()),
        Ok(Err(why)) => Err(why),
        Err(_) => return,
    };
    match started {
        Ok((user, listener, exchange)) => {
            journal.write(
                Level::Info,
                "web_socket_open",
                &[("socket", &path.display().to_string())],
            );
            serve(listener, user, Arc::new(exchange), shutdown, journal).await;
            // a file left behind is replaced by the next bind
            std::fs::remove_file(&path).unwrap_or_default();
        }
        Err(why) => {
            journal.write(Level::Warn, "web_socket_off", &[("error", &why)]);
            // an error here is a dropped sender: the daemon stops anyway
            let _stopped = shutdown.wait_for(|stopping| *stopping).await.is_ok();
        }
    }
}

/// Accepts connections on `listener` until the shutdown token turns true. Only `user` may connect.
pub async fn serve(
    listener: UnixListener,
    user: WebUser,
    exchange: Arc<Exchange>,
    mut shutdown: watch::Receiver<bool>,
    journal: Journal,
) {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut connections = JoinSet::new();
    loop {
        while connections.try_join_next().is_some() {}
        let accepted = tokio::select! {
            _ = shutdown.wait_for(|stopping| *stopping) => return,
            accepted = listener.accept() => accepted,
        };
        let stream = match accepted {
            Ok((stream, _address)) => stream,
            Err(error) => {
                journal.write(
                    Level::Warn,
                    "web_socket_accept_failed",
                    &[("error", &error.to_string())],
                );
                tokio::time::sleep(ACCEPT_PAUSE).await;
                continue;
            }
        };
        let id = NUMBER.fetch_add(1, Ordering::Relaxed).to_string();
        let (stream, slot) = match admit(stream, user, &slots) {
            Ok(admitted) => admitted,
            Err((event, why)) => {
                journal.write(Level::Warn, event, &[("connection", &id), why.as_field()]);
                continue;
            }
        };
        let exchange = Arc::clone(&exchange);
        connections.spawn_blocking(move || {
            let _slot = slot;
            match exchange.serve(&stream) {
                Ok(op) => journal.write(
                    Level::Debug,
                    "web_socket_answered",
                    &[("connection", &id), ("op", op)],
                ),
                Err(refusal) => journal.write(
                    Level::Warn,
                    "web_socket_refused",
                    &[("connection", &id), ("error", &refusal.to_string())],
                ),
            }
        });
    }
}

/// Why a connection was not admitted, for its journal line.
enum NotAdmitted {
    /// The uid of the peer, or why it is not known.
    Uid(String),
    /// What failed.
    Error(String),
    /// All slots are taken.
    Busy,
}

impl NotAdmitted {
    fn as_field(&self) -> (&'static str, &str) {
        match self {
            NotAdmitted::Uid(uid) => ("uid", uid),
            NotAdmitted::Error(error) => ("error", error),
            NotAdmitted::Busy => ("slots", "all taken"),
        }
    }
}

/// The connection as a blocking stream with its slot, when `user` made it and a slot is free; else the journal event and why. A
/// connection that is not admitted is closed without a reply.
fn admit(
    stream: tokio::net::UnixStream,
    user: WebUser,
    slots: &Arc<Semaphore>,
) -> Result<(UnixStream, OwnedSemaphorePermit), (&'static str, NotAdmitted)> {
    let peer = stream.peer_cred().map(|credentials| credentials.uid());
    if peer.as_ref().ok() != Some(&user.uid) {
        let uid = peer.map_or_else(|error| format!("unknown ({error})"), |uid| uid.to_string());
        return Err(("web_socket_refused", NotAdmitted::Uid(uid)));
    }
    let slot = Arc::clone(slots)
        .try_acquire_owned()
        .map_err(|_full| ("web_socket_busy", NotAdmitted::Busy))?;
    let stream = blocking(stream)
        .map_err(|error| ("web_socket_failed", NotAdmitted::Error(error.to_string())))?;
    Ok((stream, slot))
}

/// The accepted connection as a blocking std stream; the exchange sets the time limit of each line ([`Deadline`]).
fn blocking(stream: tokio::net::UnixStream) -> io::Result<UnixStream> {
    let stream = stream.into_std()?;
    stream.set_nonblocking(false)?;
    Ok(stream)
}

//! The follow streams in Rust (#1432, `streams` in `webRustRoutes`): `GET /api/sys/jobs/stream/<unit>`, `GET /api/logs/stream/<kind>` and
//! `GET /api/netmap/stream` of scripts/web-serve.py. As `events`, this side holds the browser's connection, checks the `Origin` of a log
//! stream and writes what the daemon says as server-sent events; the session, the role, the words, the caps and the follow programs are
//! the daemon's. A request with `Authorization: Bearer` stays with web-serve.py.

use super::client::Client;
use super::daemon::{self, DaemonError};
use super::dumps;
use super::reads;
use super::reads::query;
use super::reply::{self, Body};
use super::signin::body::same_origin;
use super::signin::session_cookie;
use super::static_files::unquote;
use super::text::{header_text, is_bearer};
use crate::journal::Journal;
use hobnix_core::api::socket::{
    Credential, JobLine, JobStreamRequest, LogLine, LogStreamRequest, NetmapLine,
    NetmapStreamRequest, Request as DaemonRequest, StreamOpened,
};
use hobnix_core::log::Level;
use hyper::body::Bytes;
use hyper::header::ORIGIN;
use hyper::{Method, Request, Response};
use serde::de::DeserializeOwned;
use serde_json::json;
use std::path::PathBuf;
use tokio::sync::mpsc;

const JOBS: &str = "/api/sys/jobs/stream/";
const LOGS: &str = "/api/logs/stream/";
const NETMAP: &str = "/api/netmap/stream";

/// Lines the browser's connection may fall behind by before the stream ends (the daemon holds the rest).
const BACKLOG: usize = 64;

/// What the group needs, read once at start.
#[derive(Debug, Clone)]
pub(crate) struct Streams {
    /// The daemon's web socket (`HS_WEB_DAEMON_SOCKET`).
    pub(crate) daemon_socket: PathBuf,
}

/// The stream a request asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Route {
    /// A job, by unit (decoded as the path gave it).
    Job(String),
    /// A log, by kind (as the path gave it).
    Log(String),
    /// The counters of the network map.
    Netmap,
}

/// The stream `request` asks for, or None when this group does not answer it.
pub(crate) fn route<B>(request: &Request<B>) -> Option<Route> {
    let uri = request.uri();
    if request.method() != Method::GET
        || uri.scheme().is_some()
        || uri.authority().is_some()
        || is_bearer(request.headers())
    {
        return None;
    }
    let path = uri.path();
    if path == NETMAP {
        return Some(Route::Netmap);
    }
    if let Some(unit) = path.strip_prefix(JOBS) {
        return Some(Route::Job(unquote(unit)));
    }
    path.strip_prefix(LOGS)
        .map(|kind| Route::Log(kind.to_owned()))
}

/// One stream.
pub(crate) async fn serve<B>(
    route: Route,
    request: &Request<B>,
    client: &Client,
    streams: &Streams,
    journal: Journal,
    id: u64,
) -> Response<Body> {
    let Some(token) = session_cookie(request.headers()) else {
        return reads::respond(401, &json!({"error": "not signed in"}), &[], client);
    };
    if matches!(route, Route::Log(_))
        && request.headers().contains_key(ORIGIN)
        && !header_text(request.headers(), ORIGIN).is_empty()
        && !same_origin(request.headers())
    {
        return reads::respond(403, &json!({"error": "origin"}), &[], client);
    }
    let credential = Credential::Cookie { token, csrf: None };
    let address = client.address.clone();
    let pairs = query::parse_qs(request.uri().query().unwrap_or_default());
    let (asked, kind) = match route {
        Route::Job(unit) => {
            let from = first(&pairs, "from");
            let asked = JobStreamRequest {
                credential,
                client: address,
                unit,
                from,
            };
            (DaemonRequest::JobStream(asked), Kind::Job)
        }
        Route::Log(kind) => {
            let asked = LogStreamRequest {
                credential,
                client: address,
                kind,
                query: pairs,
            };
            (DaemonRequest::LogStream(asked), Kind::Log)
        }
        Route::Netmap => {
            let asked = NetmapStreamRequest {
                credential,
                client: address,
            };
            (DaemonRequest::NetmapStream(asked), Kind::Netmap)
        }
    };
    let socket = streams.daemon_socket.clone();
    let opened = tokio::task::spawn_blocking(move || open(&socket, &asked)).await;
    match opened {
        Ok(Ok((lines, StreamOpened::Open))) => {
            let (tx, rx) = mpsc::channel(BACKLOG);
            tokio::task::spawn_blocking(move || pump(kind, lines, &tx, journal, id));
            tier(kind, reply::event_stream(rx, client.is_https))
        }
        Ok(Ok((_, refused))) => tier(kind, refusal(refused, kind, client)),
        Ok(Err(error)) => failed(&error, journal, id, client),
        Err(joined) => failed(
            &DaemonError::Away(std::io::Error::other(joined)),
            journal,
            id,
            client,
        ),
    }
}

/// The job stream is the one public stream of this group (ADR 0039 rule 2).
fn tier(kind: Kind, response: Response<Body>) -> Response<Body> {
    match kind {
        Kind::Job => reply::public(response),
        Kind::Log | Kind::Netmap => response,
    }
}

/// The first value of `name`, or empty.
fn first(pairs: &[(String, String)], name: &str) -> String {
    pairs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
        .unwrap_or_default()
}

/// Which stream, for the lines and the refusals.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Job,
    Log,
    Netmap,
}

fn open(
    socket: &std::path::Path,
    asked: &DaemonRequest,
) -> Result<(daemon::Lines, StreamOpened), DaemonError> {
    let mut lines = daemon::open_lines(socket, asked)?;
    let opened = lines.read::<StreamOpened>()?.ok_or_else(|| {
        DaemonError::Away(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
    })?;
    Ok((lines, opened))
}

/// Copies the lines of the daemon to the browser until either side is gone.
fn pump(kind: Kind, mut lines: daemon::Lines, tx: &mpsc::Sender<Bytes>, journal: Journal, id: u64) {
    if tx
        .blocking_send(Bytes::from_static(b"retry: 3000\n\n"))
        .is_err()
    {
        return;
    }
    let result = match kind {
        Kind::Job => copy(&mut lines, tx, sse_job),
        Kind::Log => copy(&mut lines, tx, sse_log),
        Kind::Netmap => copy(&mut lines, tx, sse_netmap),
    };
    if let Err(error) = result {
        journal.write(
            Level::Debug,
            "stream_ended",
            &[("request", &id.to_string()), ("error", &error.to_string())],
        );
    }
}

fn copy<L: DeserializeOwned>(
    lines: &mut daemon::Lines,
    tx: &mpsc::Sender<Bytes>,
    write: fn(&L) -> String,
) -> Result<(), DaemonError> {
    while let Some(line) = lines.read::<L>()? {
        if tx.blocking_send(Bytes::from(write(&line))).is_err() {
            break;
        }
    }
    Ok(())
}

const BEAT: &str = ": ping\n\nevent: beat\ndata: {}\n\n";
const END: &str = "event: end\ndata: {}\n\n";

/// A followed job as `_jobs_stream` writes it.
pub(crate) fn sse_job(line: &JobLine) -> String {
    match line {
        JobLine::Rows { rows } => format!("data: {}\n\n", dumps::value(&json!({"rows": rows}))),
        JobLine::Beat => BEAT.to_owned(),
        JobLine::End => END.to_owned(),
    }
}

/// A followed log as `_logs_stream` writes it.
pub(crate) fn sse_log(line: &LogLine) -> String {
    match line {
        LogLine::Lines { lines } => format!("data: {}\n\n", dumps::value(&json!({"lines": lines}))),
        LogLine::Ping => ": ping\n\n".to_owned(),
        LogLine::End => END.to_owned(),
    }
}

/// The network map as `_netmap_stream` writes it.
pub(crate) fn sse_netmap(line: &NetmapLine) -> String {
    match line {
        NetmapLine::Sample { time, rows } => {
            format!(
                "data: {}\n\n",
                dumps::value(&json!({"t": time, "rows": rows}))
            )
        }
        NetmapLine::Beat => BEAT.to_owned(),
        NetmapLine::End => END.to_owned(),
    }
}

fn refusal(refused: StreamOpened, kind: Kind, client: &Client) -> Response<Body> {
    match refused {
        StreamOpened::Refused { refusal } => reads::refusal_response(refusal, client),
        StreamOpened::Unknown => reads::respond(404, &json!({"error": "unknown"}), &[], client),
        StreamOpened::Full => {
            let message = match kind {
                Kind::Log => "too many open log streams",
                Kind::Job | Kind::Netmap => "too many open streams",
            };
            reads::respond(503, &json!({"error": message}), &[], client)
        }
        StreamOpened::Unavailable => {
            reads::respond(503, &json!({"error": "could not start"}), &[], client)
        }
        // the daemon says `open` only when it is: a line of another shape is a daemon that is not understood
        StreamOpened::Open => reads::away(&DaemonError::TooLong, client),
    }
}

fn failed(error: &DaemonError, journal: Journal, id: u64, client: &Client) -> Response<Body> {
    journal.write(
        Level::Warn,
        "daemon_away",
        &[
            ("request", &id.to_string()),
            ("route", "streams"),
            ("error", &error.to_string()),
        ],
    );
    reads::away(error, client)
}

#[cfg(test)]
mod tests;

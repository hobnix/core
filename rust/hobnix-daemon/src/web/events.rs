//! The event stream in Rust (#1431 step 6c, `events` in `webRustRoutes`): `GET /api/events` of scripts/web-serve.py (`_events`). This side
//! holds the browser's connection (ADR 0037 rule 19), checks the `Origin`, asks the daemon for one stream and writes what it says as
//! server-sent events; the session, the topics, the number of streams and the replay are the daemon's. A request with
//! `Authorization: Bearer` stays with web-serve.py, as every route that tokens may not use.

use super::client::Client;
use super::daemon::{self, DaemonError};
use super::dumps;
use super::reads;
use super::reads::query;
use super::reply::{self, Body};
use super::signin::body::same_origin;
use super::signin::session_cookie;
use super::text::{header_text, is_bearer};
use crate::journal::Journal;
use hobnix_core::api::socket::{
    Credential, EventsOpened, EventsRequest, Request as DaemonRequest, StreamLine,
};
use hobnix_core::log::Level;
use hyper::body::Bytes;
use hyper::header::ORIGIN;
use hyper::{Method, Request, Response};
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::sync::mpsc;

/// What the group needs, read once at start.
#[derive(Debug, Clone)]
pub(crate) struct Events {
    /// The daemon's web socket (`HS_WEB_DAEMON_SOCKET`).
    pub(crate) daemon_socket: PathBuf,
}

/// Lines the browser's connection may fall behind by before the stream ends (the daemon holds the rest).
const BACKLOG: usize = 64;

/// True when this group answers `request`.
pub(crate) fn is_stream<B>(request: &Request<B>) -> bool {
    let uri = request.uri();
    request.method() == Method::GET
        && uri.path() == "/api/events"
        && uri.scheme().is_none()
        && uri.authority().is_none()
        && !is_bearer(request.headers())
}

/// One stream.
pub(crate) async fn serve<B>(
    request: &Request<B>,
    client: &Client,
    events: &Events,
    journal: Journal,
    id: u64,
) -> Response<Body> {
    let Some(token) = session_cookie(request.headers()) else {
        return reads::respond(401, &json!({"error": "not signed in"}), &[], client);
    };
    if request.headers().contains_key(ORIGIN)
        && !header_text(request.headers(), ORIGIN).is_empty()
        && !same_origin(request.headers())
    {
        return reads::respond(403, &json!({"error": "origin"}), &[], client);
    }
    let pairs = query::parse_all(request.uri().query().unwrap_or_default());
    let first = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let asked = EventsRequest {
        credential: Credential::Cookie { token, csrf: None },
        client: client.address.clone(),
        topics: first("topics"),
        sid: first("sid").unwrap_or_default(),
        // the header wins over the query (ADR 0039 rule 11)
        last_event_id: Some(header_text(request.headers(), "last-event-id"))
            .filter(|sent| !sent.trim().is_empty())
            .or_else(|| first("after"))
            .unwrap_or_default(),
    };
    let socket = events.daemon_socket.clone();
    let opened = tokio::task::spawn_blocking(move || open(&socket, asked)).await;
    match opened {
        Ok(Ok((lines, EventsOpened::Open))) => {
            let (tx, rx) = mpsc::channel(BACKLOG);
            tokio::task::spawn_blocking(move || pump(lines, &tx, journal, id));
            reply::public(reply::event_stream(rx, client.is_https))
        }
        Ok(Ok((_, refused))) => reply::public(refusal(refused, client)),
        Ok(Err(error)) => failed(&error, journal, id, client),
        Err(joined) => failed(
            &DaemonError::Away(std::io::Error::other(joined)),
            journal,
            id,
            client,
        ),
    }
}

fn open(
    socket: &std::path::Path,
    asked: EventsRequest,
) -> Result<(daemon::Lines, EventsOpened), DaemonError> {
    let mut lines = daemon::open_lines(socket, &DaemonRequest::Events(asked))?;
    let opened = lines.read::<EventsOpened>()?.ok_or_else(|| {
        DaemonError::Away(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
    })?;
    Ok((lines, opened))
}

/// Copies the lines of the daemon to the browser until either side is gone.
fn pump(mut lines: daemon::Lines, tx: &mpsc::Sender<Bytes>, journal: Journal, id: u64) {
    if tx
        .blocking_send(Bytes::from_static(b"retry: 3000\n\n"))
        .is_err()
    {
        return;
    }
    loop {
        match lines.read::<StreamLine>() {
            Ok(Some(line)) => {
                if tx.blocking_send(Bytes::from(sse(&line))).is_err() {
                    return;
                }
            }
            Ok(None) => return,
            Err(error) => {
                journal.write(
                    Level::Debug,
                    "stream_ended",
                    &[("request", &id.to_string()), ("error", &error.to_string())],
                );
                return;
            }
        }
    }
}

/// One line of the daemon as the bytes `_events` writes: the event name, and for a row of the log its id.
pub(crate) fn sse(line: &StreamLine) -> String {
    match line {
        StreamLine::Changed { topic, generation } => {
            let data = dumps::value(&json!({"topic": topic, "gen": generation}));
            format!("event: changed\ndata: {data}\n\n")
        }
        StreamLine::Domain { row } => {
            let id = row.get("id").and_then(Value::as_i64).unwrap_or_default();
            format!("id: {id}\nevent: domain\ndata: {}\n\n", dumps::value(row))
        }
        StreamLine::Resync => "event: resync\ndata: {}\n\n".to_owned(),
        StreamLine::Down => "event: down\ndata: {}\n\n".to_owned(),
        StreamLine::Up => "event: up\ndata: {}\n\n".to_owned(),
        // keeps proxies from closing an idle stream; `beat` lets the page see a stalled one
        StreamLine::Beat => ": ping\n\nevent: beat\ndata: {}\n\n".to_owned(),
    }
}

fn refusal(refused: EventsOpened, client: &Client) -> Response<Body> {
    match refused {
        EventsOpened::Refused { refusal } => reads::refusal_response(refusal, client),
        EventsOpened::Full => {
            reads::respond(503, &json!({"error": "too many open streams"}), &[], client)
        }
        EventsOpened::BadTopics => reads::respond(
            400,
            &json!({"error": "topics must be a comma separated list of topic names."}),
            &[],
            client,
        ),
        // the daemon says `open` only when it is: a line of another shape is a daemon that is not understood
        EventsOpened::Open => reads::away(&DaemonError::TooLong, client),
    }
}

fn failed(error: &DaemonError, journal: Journal, id: u64, client: &Client) -> Response<Body> {
    journal.write(
        Level::Warn,
        "daemon_away",
        &[
            ("request", &id.to_string()),
            ("route", "events"),
            ("error", &error.to_string()),
        ],
    );
    reads::away(error, client)
}

#[cfg(test)]
mod tests;

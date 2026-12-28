//! The reads group in Rust (#1431 step 4, `reads` in `webRustRoutes`): `GET /api/sys/<words>` of scripts/web-serve.py (`_sys`). This side
//! splits the path and the query as Python does and writes the answer; the session, the role, the allowlist and the cache are the
//! daemon's (ADR 0037 rule 9). The job stream (`/api/sys/jobs/stream/...`) and a request with `Authorization: Bearer` stay with
//! web-serve.py until the groups that tokens may use are in Rust.

pub(super) mod query;

use super::client::Client;
use super::daemon::{self, DaemonError};
use super::reply::{self, Body};
use super::signin::session_cookie;
use super::static_files::unquote;
use super::text::is_bearer;
use super::{dumps, hello};
use crate::journal::Journal;
use hobnix_core::api::socket::{
    AuthOutcome, Credential, DAEMON_PROTOCOL, ReadOutcome, ReadRequest, Request as DaemonRequest,
};
use hobnix_core::log::Level;
use hyper::body::Bytes;
use hyper::header::{HeaderName, HeaderValue, RETRY_AFTER, WWW_AUTHENTICATE};
use hyper::{Method, Request, Response, StatusCode};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

/// The path of the reads.
const PREFIX: &str = "/api/sys/";

/// The path of the job stream, which stays with web-serve.py.
const STREAM: &str = "/api/sys/jobs/stream/";

/// What the group needs, read once at start.
#[derive(Debug, Clone)]
pub(crate) struct Reads {
    /// The daemon's web socket (`HS_WEB_DAEMON_SOCKET`).
    pub(crate) daemon_socket: PathBuf,
}

/// True when this group answers `request`.
pub(crate) fn is_read<B>(request: &Request<B>) -> bool {
    let uri = request.uri();
    let path = uri.path();
    [Method::GET, Method::HEAD].contains(request.method())
        && path.starts_with(PREFIX)
        && !path.starts_with(STREAM)
        && uri.scheme().is_none()
        && uri.authority().is_none()
        && !is_bearer(request.headers())
}

/// One read.
pub(crate) async fn serve<B>(
    request: &Request<B>,
    client: &Client,
    reads: &Reads,
    journal: Journal,
    id: u64,
) -> Response<Body> {
    let Some(token) = session_cookie(request.headers()) else {
        return respond(401, &json!({"error": "not signed in"}), &[], client);
    };
    let words = request
        .uri()
        .path()
        .strip_prefix(PREFIX)
        .unwrap_or_default()
        .split('/')
        .filter(|word| !word.is_empty())
        .map(unquote)
        .collect::<Vec<String>>();
    // the job reads are the public reads (ADR 0039 rule 2)
    let is_public = words.first().is_some_and(|word| word == "jobs");
    let (pairs, fresh) = query::parse(request.uri().query().unwrap_or_default());
    let asked = ReadRequest {
        credential: Credential::Cookie { token, csrf: None },
        client: client.address.clone(),
        words,
        query: pairs,
        fresh,
    };
    let socket = reads.daemon_socket.clone();
    let answer = daemon::ask(socket, DaemonRequest::Read(asked))
        .await
        .and_then(|value| serde_json::from_value(value).map_err(DaemonError::Unreadable));
    match answer {
        Ok(outcome) if is_public => reply::public(outcome_response(outcome, client)),
        Ok(outcome) => outcome_response(outcome, client),
        Err(error) => {
            journal.write(
                Level::Warn,
                "daemon_away",
                &[
                    ("request", &id.to_string()),
                    ("route", "read"),
                    ("error", &error.to_string()),
                ],
            );
            away(&error, client)
        }
    }
}

/// The answer of the daemon as the browser gets it.
fn outcome_response(outcome: ReadOutcome, client: &Client) -> Response<Body> {
    match outcome {
        ReadOutcome::Answer {
            code,
            body,
            age,
            updated,
            status,
            headers,
        } => {
            let mut extra = Vec::new();
            if let Some(age) = age {
                extra.push(("x-hs-age".to_string(), age.to_string()));
            }
            if let Some(updated) = updated {
                extra.push(("x-hs-updated".to_string(), updated));
            }
            if let Some(status) = status {
                extra.push(("x-hs-status".to_string(), status));
            }
            extra.extend(headers);
            respond(code, &body, &extra, client)
        }
        ReadOutcome::Refused { refusal } => refusal_response(refusal, client),
        ReadOutcome::Unknown => respond(404, &json!({"error": "unknown"}), &[], client),
    }
}

/// A refusal as `_json` writes it: the `error`, then what the refusal adds to the body and the headers.
pub(super) fn refusal_response(refusal: AuthOutcome, client: &Client) -> Response<Body> {
    let AuthOutcome::Refused {
        status,
        error,
        retry_after,
        bearer,
        required,
        role,
    } = refusal
    else {
        return respond(500, &json!({"error": "unknown"}), &[], client);
    };
    let mut body = Map::new();
    body.insert("error".to_string(), Value::String(error));
    let mut extra = Vec::new();
    if let Some(seconds) = retry_after {
        if !bearer {
            body.insert("retry_after".to_string(), json!(seconds));
        }
        extra.push((RETRY_AFTER.to_string(), seconds.to_string()));
    }
    if let (Some(required), Some(role)) = (required, role) {
        body.insert("required".to_string(), json!(required));
        body.insert("role".to_string(), json!(role));
    }
    if bearer {
        extra.push((WWW_AUTHENTICATE.to_string(), "Bearer".to_string()));
    }
    respond(status, &Value::Object(body), &extra, client)
}

/// The 503 for a daemon that gave no answer (rule 11).
pub(super) fn away(error: &DaemonError, client: &Client) -> Response<Body> {
    let (status, text) = match error {
        DaemonError::Protocol => (503, hello::refusal(true)),
        DaemonError::Refused { code, error } if code != DAEMON_PROTOCOL => {
            (503, dumps::value(&json!({ "code": code, "error": error })))
        }
        DaemonError::Refused { .. }
        | DaemonError::Away(_)
        | DaemonError::Unreadable(_)
        | DaemonError::TooLong => (503, hello::refusal(false)),
    };
    write(status, text, &[], client)
}

pub(super) fn respond(
    status: u16,
    body: &Value,
    extra: &[(String, String)],
    client: &Client,
) -> Response<Body> {
    write(status, dumps::value(body), extra, client)
}

pub(super) fn write(
    status: u16,
    body: String,
    extra: &[(String, String)],
    client: &Client,
) -> Response<Body> {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = reply::answer(
        status,
        "application/json",
        Bytes::from(body.into_bytes()),
        HeaderValue::from_static(reply::CSP),
        client.is_https,
    );
    for (name, value) in extra {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            response.headers_mut().append(name, value);
        }
    }
    response
}

#[cfg(test)]
mod tests;

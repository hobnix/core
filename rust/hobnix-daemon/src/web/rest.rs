//! The small routes of the web interface in Rust (#1433 step 1, `rest` in `webRustRoutes`): `GET /api/settings-layout`, `GET` and
//! `POST /api/changes/seen` of scripts/web-serve.py. A get needs a session cookie (401); a post follows the order of `do_POST`: the origin,
//! a session cookie, a JSON object, with the 401 or 403 of the gate first even for a bad body. The daemon decides the rest. A request with
//! `Authorization: Bearer` stays with web-serve.py.

use super::changes::{Asked, Changes};
use super::client::Client;
use super::reads::respond;
use super::reply::Body;
use super::signin::body::{Parsed, json_body, read_body, same_origin};
use super::signin::{csrf, session_cookie};
use super::text::is_bearer;
use crate::journal::Journal;
use hobnix_core::api::socket::{Credential, Request as DaemonRequest, RestRequest, RestRoute};
use hyper::{Method, Request, Response};
use serde_json::{Value, json};
use std::path::PathBuf;

/// The longest body of a post (`_read` default of web-serve.py).
const MAX_BODY: usize = 4096;

/// What the group needs, read once at start.
#[derive(Debug, Clone)]
pub(crate) struct Rest {
    /// The daemon's web socket (`HS_WEB_DAEMON_SOCKET`).
    pub(crate) daemon_socket: PathBuf,
}

/// Which route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    /// `GET /api/settings-layout`.
    SettingsLayout,
    /// `GET /api/changes/seen`.
    ChangesSeen,
    /// `POST /api/changes/seen`.
    ChangesSeenSet,
}

/// The route of `request` when this group answers it.
pub(crate) fn verb<B>(request: &Request<B>) -> Option<Verb> {
    let uri = request.uri();
    if uri.scheme().is_some() || uri.authority().is_some() || is_bearer(request.headers()) {
        return None;
    }
    let reading = [Method::GET, Method::HEAD].contains(request.method());
    match (uri.path(), reading, request.method() == Method::POST) {
        ("/api/settings-layout", true, _) => Some(Verb::SettingsLayout),
        ("/api/changes/seen", true, _) => Some(Verb::ChangesSeen),
        ("/api/changes/seen", _, true) => Some(Verb::ChangesSeenSet),
        _ => None,
    }
}

/// One request.
pub(crate) async fn serve<B>(
    verb: Verb,
    request: Request<B>,
    client: &Client,
    group: &Rest,
    journal: Journal,
    id: u64,
) -> Response<Body>
where
    B: hyper::body::Body + Unpin,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let changes = Changes {
        daemon_socket: group.daemon_socket.clone(),
    };
    let asked = Asked {
        changes: &changes,
        journal,
        id,
        client,
    };
    let (parts, incoming) = request.into_parts();
    let headers = &parts.headers;
    let route = match verb {
        Verb::SettingsLayout => RestRoute::SettingsLayout,
        Verb::ChangesSeen => RestRoute::ChangesSeen,
        Verb::ChangesSeenSet => {
            let raw = read_body(headers, incoming, MAX_BODY).await;
            if !same_origin(headers) {
                return respond(403, &json!({"error": "origin"}), &[], client);
            }
            let Some(token) = session_cookie(headers) else {
                return respond(401, &json!({"error": "not signed in"}), &[], client);
            };
            let credential = Credential::Cookie {
                token,
                csrf: csrf(headers),
            };
            let Parsed::Object(body) = json_body(headers, raw.as_deref()) else {
                return asked.after_gate(credential, "need a JSON body").await;
            };
            let rev = body.get("rev").cloned().unwrap_or(Value::Null);
            return asked
                .outcome(line(credential, client, RestRoute::ChangesSeenSet { rev }))
                .await;
        }
    };
    let Some(token) = session_cookie(headers) else {
        return respond(401, &json!({"error": "not signed in"}), &[], client);
    };
    let credential = Credential::Cookie { token, csrf: None };
    asked.outcome(line(credential, client, route)).await
}

fn line(credential: Credential, client: &Client, route: RestRoute) -> DaemonRequest {
    DaemonRequest::Rest(RestRequest {
        credential,
        client: client.address.clone(),
        route,
    })
}

#[cfg(test)]
mod tests;

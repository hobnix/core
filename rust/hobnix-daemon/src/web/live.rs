//! The live-state posts in Rust (#1431 step 6c, `events` in `webRustRoutes`): `POST /api/live/refresh`, `POST /api/live/sample` and
//! `POST /api/events/subscribe` of scripts/web-serve.py. The order of `do_POST`: the origin, a session cookie, a JSON object; then
//! the daemon decides (6a, 6b). A wrong body still gets the 401 or 403 of the gate first. A request with `Authorization: Bearer` stays
//! with web-serve.py.

use super::changes::{Asked, Changes};
use super::client::Client;
use super::reads::respond;
use super::reply::Body;
use super::signin::body::{Parsed, json_body, read_body, same_origin};
use super::signin::{csrf, session_cookie};
use super::text::is_bearer;
use crate::journal::Journal;
use hobnix_core::api::socket::{
    Credential, EventsSubscribeRequest, LiveRefreshRequest, LiveSampleRequest,
    Request as DaemonRequest,
};
use hyper::{Method, Request, Response};
use serde_json::{Map, Value, json};

/// The longest body of these routes (`_read` default of web-serve.py).
const MAX_BODY: usize = 4096;

/// Which post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    /// `POST /api/live/refresh`.
    Refresh,
    /// `POST /api/live/sample`.
    Sample,
    /// `POST /api/events/subscribe`.
    Subscribe,
}

/// The verb of `request` when this group answers it.
pub(crate) fn verb<B>(request: &Request<B>) -> Option<Verb> {
    let uri = request.uri();
    if request.method() != Method::POST
        || uri.scheme().is_some()
        || uri.authority().is_some()
        || is_bearer(request.headers())
    {
        return None;
    }
    match uri.path() {
        "/api/live/refresh" => Some(Verb::Refresh),
        "/api/live/sample" => Some(Verb::Sample),
        "/api/events/subscribe" => Some(Verb::Subscribe),
        _ => None,
    }
}

/// The line for the daemon from the body of the post.
fn line(
    verb: Verb,
    credential: Credential,
    client: &Client,
    body: &Map<String, Value>,
) -> DaemonRequest {
    let client = client.address.clone();
    let field = |name: &str| body.get(name).cloned().unwrap_or(Value::Null);
    match verb {
        Verb::Refresh => DaemonRequest::LiveRefresh(LiveRefreshRequest {
            credential,
            client,
            topic: body.get("topic").and_then(Value::as_str).map(str::to_owned),
        }),
        Verb::Sample => DaemonRequest::LiveSample(LiveSampleRequest {
            credential,
            client,
            // one sample {topic, ms}, or a batch {samples: [...]}
            samples: if body.contains_key("samples") {
                field("samples")
            } else {
                json!([body])
            },
        }),
        Verb::Subscribe => DaemonRequest::EventsSubscribe(EventsSubscribeRequest {
            credential,
            client,
            sid: field("sid"),
            topics: field("topics"),
        }),
    }
}

/// One post.
pub(crate) async fn serve<B>(
    verb: Verb,
    request: Request<B>,
    client: &Client,
    changes: &Changes,
    journal: Journal,
    id: u64,
) -> Response<Body>
where
    B: hyper::body::Body + Unpin,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let (parts, incoming) = request.into_parts();
    let headers = &parts.headers;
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
    let asked = Asked {
        changes,
        journal,
        id,
        client,
    };
    let Parsed::Object(body) = json_body(headers, raw.as_deref()) else {
        return asked
            .after_gate(credential, json!({"error": "need a JSON body"}))
            .await;
    };
    asked.outcome(line(verb, credential, client, &body)).await
}

#[cfg(test)]
mod tests;

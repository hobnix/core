//! The ticket of the browser terminal in Rust (#1432 step 6a, `streams` in `webRustRoutes`): `POST /api/terminal` of
//! scripts/web-serve.py (`_terminal_ticket`). The order of `do_POST`: the origin, a session cookie, a JSON object; then the daemon decides
//! everything else (session, CSRF, role, switch, target, lock, limit; step 5a). A wrong body still gets the 401 or 403 of the gate first.
//! A request with `Authorization: Bearer` stays with web-serve.py.

use super::changes::{Asked, Changes};
use super::client::Client;
use super::reads::{refusal_response, respond};
use super::reply::Body;
use super::signin::body::{Parsed, json_body, read_body, same_origin};
use super::signin::{csrf, session_cookie};
use super::text::is_bearer;
use crate::journal::Journal;
use hobnix_core::api::socket::{
    Credential, Request as DaemonRequest, TicketOutcome, TicketRequest,
};
use hyper::{Method, Request, Response};
use serde_json::{Value, json};

/// The longest body (`_read` default of web-serve.py).
const MAX_BODY: usize = 4096;

/// True when this group answers `request`.
pub(crate) fn is_ticket<B>(request: &Request<B>) -> bool {
    let uri = request.uri();
    request.method() == Method::POST
        && uri.path() == "/api/terminal"
        && uri.scheme().is_none()
        && uri.authority().is_none()
        && !is_bearer(request.headers())
}

/// One ticket.
pub(crate) async fn serve<B>(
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
    let target = body
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let line = DaemonRequest::TerminalTicket(TicketRequest {
        credential,
        client: client.address.clone(),
        target,
    });
    match asked.ask(line).await.and_then(|value| {
        serde_json::from_value(value).map_err(super::daemon::DaemonError::Unreadable)
    }) {
        Ok(outcome) => answer(outcome, client),
        Err(error) => asked.failed(&error),
    }
}

/// The answer of the daemon as the page gets it (the words of `_terminal_ticket`).
fn answer(outcome: TicketOutcome, client: &Client) -> Response<Body> {
    let said = |status: u16, text: &str| respond(status, &json!({ "error": text }), &[], client);
    match outcome {
        TicketOutcome::Issued { ticket } => respond(200, &json!({ "ticket": ticket }), &[], client),
        TicketOutcome::Refused { refusal } => refusal_response(refusal, client),
        TicketOutcome::Off => said(
            403,
            "Switch on the browser terminal under Settings > Users and access.",
        ),
        TicketOutcome::BadTarget => said(400, "That terminal is not allowed."),
        TicketOutcome::Locked => said(
            409,
            "The storage is locked: instances are down. Unlock it first.",
        ),
        TicketOutcome::TooMany => said(
            429,
            "Too many terminals are being opened. Try again in a moment.",
        ),
    }
}

#[cfg(test)]
mod tests;

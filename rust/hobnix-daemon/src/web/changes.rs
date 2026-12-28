//! The changes group in Rust (#1431 step 5, `changes` in `webRustRoutes`): `POST /api/plan` and `POST /api/start` of
//! scripts/web-serve.py. This side checks what a browser sends, in the order of `do_POST`: the origin, the length of the body (a file
//! manager selection may make it 4 MiB), a session cookie, a JSON object and the shape of its fields. Who may change what, the
//! allowlist, the typed name and the run are the daemon's (ADR 0037 rule 9). A request with `Authorization: Bearer` stays with
//! web-serve.py until the groups that tokens may use are in Rust.

use super::client::Client;
use super::daemon::{self, DaemonError};
use super::reads::{away, refusal_response, respond};
use super::signin::body::{Parsed, json_body, read_body, same_origin};
use super::signin::{csrf, session_cookie};
use super::text::{header_text, is_bearer};
use crate::journal::Journal;
use hobnix_core::api::UNKNOWN_FIELD;
use hobnix_core::api::socket::{
    ChangeOutcome, Credential, DAEMON_LINE_TOO_LONG, PlanRequest, Presented,
    Request as DaemonRequest, SigninRequest, StartRequest,
};
use hobnix_core::log::Level;
use hyper::{Method, Request, Response, StatusCode};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::time::Duration;

use super::reply::{self, Body};

/// The longest body of a plan or start: `FM_SELECTION_BYTES` and 8 KiB for the other fields.
const MAX_BODY: usize = (4 << 20) + 8192;

/// How long a plan or start may take: `CHANGE_LIMIT` of web-serve.py and some time for the daemon to answer.
const WAIT: Duration = Duration::from_secs(75);

/// What the group needs, read once at start.
#[derive(Debug, Clone)]
pub(crate) struct Changes {
    /// The daemon's web socket (`HS_WEB_DAEMON_SOCKET`).
    pub(crate) daemon_socket: PathBuf,
}

/// Plan or start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    /// `POST /api/plan`.
    Plan,
    /// `POST /api/start`.
    Start,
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
        "/api/plan" => Some(Verb::Plan),
        "/api/start" => Some(Verb::Start),
        _ => None,
    }
}

/// The fields of the body once their types are right: `validate_change` of web-serve.py up to what the daemon decides.
struct Fields {
    area: String,
    args: Vec<String>,
    confirm: Option<String>,
    stdin: Option<Presented>,
    selection: Option<Vec<String>>,
    document: Option<Value>,
}

/// The fields of the envelope of plan and start.
const KNOWN_FIELDS: [&str; 6] = ["area", "args", "confirm", "stdin", "selection", "document"];

/// [`Asked::after_gate`] for plan and start: the gate's answer names the level, the 503 of a daemon that is away does not.
async fn after_gate_public(
    asked: &Asked<'_>,
    credential: Credential,
    text: Value,
) -> Response<Body> {
    let response = asked.after_gate(credential, text).await;
    if response.status() == StatusCode::SERVICE_UNAVAILABLE {
        return response;
    }
    reply::public(response)
}

/// A field of the wrong type.
struct WrongType;

/// An absent field and a JSON `null` are the same.
fn optional<T>(
    body: &Map<String, Value>,
    key: &str,
    read: impl Fn(&Value) -> Option<T>,
) -> Result<Option<T>, WrongType> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => read(value).map(Some).ok_or(WrongType),
    }
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

fn fields(body: &Map<String, Value>) -> Result<Fields, WrongType> {
    let area = body.get("area").and_then(Value::as_str).ok_or(WrongType)?;
    let args = body.get("args").and_then(strings).ok_or(WrongType)?;
    Ok(Fields {
        area: area.to_owned(),
        args,
        confirm: optional(body, "confirm", |value| value.as_str().map(str::to_owned))?,
        stdin: optional(body, "stdin", |value| {
            value.as_str().and_then(Presented::new)
        })?,
        selection: optional(body, "selection", strings)?,
        document: optional(body, "document", |value| Some(value.clone()))?,
    })
}

/// One plan or start.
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
        let text = json!({"error": "need a JSON body"});
        return after_gate_public(&asked, credential, text).await;
    };
    if body.keys().any(|key| !KNOWN_FIELDS.contains(&key.as_str())) {
        // a public request is strict (ADR 0039 rule 7)
        let text = json!({"error": "The request has a field this server does not know.", "code": UNKNOWN_FIELD});
        return after_gate_public(&asked, credential, text).await;
    }
    let Ok(fields) = fields(&body) else {
        let text = json!({"error": "That change is not allowed."});
        return after_gate_public(&asked, credential, text).await;
    };
    let request_id = (verb == Verb::Start && headers.contains_key("idempotency-key"))
        .then(|| header_text(headers, "idempotency-key"));
    asked.run(verb, credential, fields, request_id).await
}

pub(super) struct Asked<'a> {
    pub(super) changes: &'a Changes,
    pub(super) journal: Journal,
    pub(super) id: u64,
    pub(super) client: &'a Client,
}

impl Asked<'_> {
    /// A request whose body is wrong still gets the 401 or 403 of the gate first: the daemon is asked for a session operation that
    /// changes nothing (an end of no session); what it answers past the gate is `text` as a 400.
    pub(super) async fn after_gate(&self, credential: Credential, body: Value) -> Response<Body> {
        let Credential::Cookie { token, csrf } = credential else {
            return respond(400, &body, &[], self.client);
        };
        let probe = SigninRequest::SessionsEnd {
            cookie: token,
            csrf,
            id: None,
            client: self.client.address.clone(),
        };
        let answer = self.ask(DaemonRequest::Signin(probe)).await;
        match answer {
            Ok(value) => match gate_status(&value) {
                Some(status @ (401 | 403)) => self.gate_answer(status, &value),
                _ => respond(400, &body, &[], self.client),
            },
            Err(error) => self.failed(&error),
        }
    }

    fn gate_answer(&self, status: u64, value: &Value) -> Response<Body> {
        let body = value.get("body").cloned().unwrap_or(Value::Null);
        let status = u16::try_from(status).unwrap_or(500);
        respond(status, &body, &[], self.client)
    }

    /// The answer of the daemon to `request`, as an HTTP answer.
    pub(super) async fn outcome(&self, request: DaemonRequest) -> Response<Body> {
        let outcome = self
            .ask(request)
            .await
            .and_then(|value| serde_json::from_value(value).map_err(DaemonError::Unreadable));
        match outcome {
            Ok(ChangeOutcome::Answer { code, body }) => respond(code, &body, &[], self.client),
            Ok(ChangeOutcome::Refused { refusal }) => refusal_response(refusal, self.client),
            Err(error) => self.failed(&error),
        }
    }

    async fn run(
        &self,
        verb: Verb,
        credential: Credential,
        fields: Fields,
        request_id: Option<String>,
    ) -> Response<Body> {
        let plan = PlanRequest {
            credential,
            client: self.client.address.clone(),
            area: fields.area,
            args: fields.args,
            confirm: fields.confirm,
            stdin: fields.stdin,
            selection: fields.selection,
            document: fields.document,
        };
        let request = match verb {
            Verb::Plan => DaemonRequest::Plan(plan),
            Verb::Start => DaemonRequest::Start(start_of(plan, request_id)),
        };
        let outcome = self
            .ask(request)
            .await
            .and_then(|value| serde_json::from_value(value).map_err(DaemonError::Unreadable));
        match outcome {
            Ok(ChangeOutcome::Answer { code, body }) => {
                reply::public(respond(code, &body, &[], self.client))
            }
            Ok(ChangeOutcome::Refused { refusal }) => {
                reply::public(refusal_response(refusal, self.client))
            }
            Err(error) => self.failed(&error),
        }
    }

    pub(super) async fn ask(&self, request: DaemonRequest) -> Result<Value, DaemonError> {
        let socket = self.changes.daemon_socket.clone();
        daemon::ask_within(socket, request, WAIT).await
    }

    /// The answer when the daemon gave none; a line over the limit is the 413 of that code.
    pub(super) fn failed(&self, error: &DaemonError) -> Response<Body> {
        self.journal.write(
            Level::Warn,
            "daemon_away",
            &[
                ("request", &self.id.to_string()),
                ("route", "change"),
                ("error", &error.to_string()),
            ],
        );
        match error {
            DaemonError::Refused { code, error } if code == DAEMON_LINE_TOO_LONG => respond(
                413,
                &json!({ "error": error, "code": DAEMON_LINE_TOO_LONG }),
                &[],
                self.client,
            ),
            DaemonError::Refused { .. }
            | DaemonError::Away(_)
            | DaemonError::Protocol
            | DaemonError::Unreadable(_)
            | DaemonError::TooLong => away(error, self.client),
        }
    }
}

/// The status of a session operation's answer (`SigninAnswer`) as the daemon wrote it.
fn gate_status(value: &Value) -> Option<u64> {
    value.get("status")?.as_u64()
}

fn start_of(plan: PlanRequest, request_id: Option<String>) -> StartRequest {
    StartRequest {
        credential: plan.credential,
        client: plan.client,
        area: plan.area,
        args: plan.args,
        confirm: plan.confirm,
        stdin: plan.stdin,
        selection: plan.selection,
        document: plan.document,
        request_id,
    }
}

#[cfg(test)]
mod tests;

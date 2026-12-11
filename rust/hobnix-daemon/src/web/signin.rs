//! The sign-in group in Rust (#1430 step 5, `signin` in `webRustRoutes`): `GET /api/session`, `GET /api/sessions`, and `POST /api/login`,
//! `/api/setup`, `/api/logout`, `/api/sessions/end`, `/api/sessions/end-others`, in the order of `do_GET` and `do_POST` of
//! scripts/web-serve.py. This side checks what a browser sends (the origin, the length and type of the body, its JSON shape); every
//! decision about a person, a password or a session is the daemon's (ADR 0037 rule 9). A request with `Authorization: Bearer` stays with
//! web-serve.py until the groups that tokens may use are in Rust. A request that stays there with a cookie moves the session's `seen`
//! on ([`touch`]).

pub(super) mod body;
mod post;

use super::client::Client;
use super::daemon::{self, DaemonError, LOOKUP_TIMEOUT};
use super::reply::{self, Body};
use super::text::{header_text, is_bearer, python_strip};
use super::{dumps, hello};
use crate::journal::Journal;
use body::read_body;
use hobnix_core::api::socket::{
    DAEMON_PROTOCOL, Presented, Request as DaemonRequest, SetCookie, SigninAnswer, SigninRequest,
};
use hobnix_core::log::Level;
use hyper::body::Bytes;
use hyper::header::{self, CONNECTION, COOKIE, HeaderValue, USER_AGENT};
use hyper::{HeaderMap, Method, Request, Response, StatusCode};
use post::post;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The name of the session cookie.
const COOKIE_NAME: &str = "hs_session";

/// The longest body of these routes (`_read` default of web-serve.py).
const MAX_BODY: usize = 4096;

/// What the group needs, read once at start.
#[derive(Debug, Clone)]
pub(crate) struct Signin {
    /// The daemon's web socket (`HS_WEB_DAEMON_SOCKET`).
    pub(crate) daemon_socket: PathBuf,
}

/// The routes of the group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    /// `GET /api/session`.
    Session,
    /// `GET /api/sessions`.
    Sessions,
    /// `POST /api/login`.
    Login,
    /// `POST /api/setup`.
    Setup,
    /// `POST /api/logout`.
    Logout,
    /// `POST /api/sessions/end`.
    SessionsEnd,
    /// `POST /api/sessions/end-others`.
    SessionsEndOthers,
}

/// The route of `request` when this group answers it; None to forward it. A request with a bearer token and one in another form than
/// the origin form stay with web-serve.py.
pub(crate) fn route<B>(request: &Request<B>) -> Option<Route> {
    let uri = request.uri();
    let path = uri.path();
    if is_bearer(request.headers())
        || uri.scheme().is_some()
        || uri.authority().is_some()
        || !path.starts_with('/')
    {
        return None;
    }
    match (request.method(), path) {
        (&Method::GET | &Method::HEAD, "/api/session") => Some(Route::Session),
        (&Method::GET | &Method::HEAD, "/api/sessions") => Some(Route::Sessions),
        (&Method::POST, "/api/login") => Some(Route::Login),
        (&Method::POST, "/api/setup") => Some(Route::Setup),
        (&Method::POST, "/api/logout") => Some(Route::Logout),
        (&Method::POST, "/api/sessions/end") => Some(Route::SessionsEnd),
        (&Method::POST, "/api/sessions/end-others") => Some(Route::SessionsEndOthers),
        _ => None,
    }
}

/// An answer before it is written: the status, the text of the body and what the daemon adds to the headers.
struct Out {
    status: u16,
    body: String,
    cookie: Option<SetCookie>,
    retry_after: Option<u64>,
    /// The body was too long to read: the connection ends (`close_connection`).
    close: bool,
}

impl Out {
    fn fixed(status: u16, body: &Value) -> Out {
        Out {
            status,
            body: dumps::value(body),
            cookie: None,
            retry_after: None,
            close: false,
        }
    }

    fn error(status: u16, text: &str) -> Out {
        Out::fixed(status, &json!({ "error": text }))
    }

    fn not_signed_in() -> Out {
        Out::error(401, "not signed in")
    }

    fn bad_body() -> Out {
        Out::error(400, "need a JSON body")
    }

    fn of(answer: SigninAnswer) -> Out {
        Out {
            status: answer.status,
            body: dumps::value(&answer.body),
            cookie: answer.cookie,
            retry_after: answer.retry_after,
            close: false,
        }
    }
}

/// One request of the group.
pub(crate) async fn serve<B>(
    route: Route,
    request: Request<B>,
    client: &Client,
    signin: &Signin,
    journal: Journal,
    id: u64,
) -> Response<Body>
where
    B: hyper::body::Body + Unpin,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let (parts, body) = request.into_parts();
    let headers = &parts.headers;
    let asked = Asker {
        signin,
        journal,
        id,
    };
    let out = match route {
        Route::Session | Route::Sessions => get(route, headers, &asked).await,
        Route::Login
        | Route::Setup
        | Route::Logout
        | Route::SessionsEnd
        | Route::SessionsEndOthers => {
            let raw = read_body(headers, body, MAX_BODY).await;
            post(route, headers, raw, client, &asked).await
        }
    };
    respond(out, client.is_https)
}

/// What a question to the daemon needs.
struct Asker<'a> {
    signin: &'a Signin,
    journal: Journal,
    id: u64,
}

impl Asker<'_> {
    /// The daemon's answer to a session operation, or the 503 of rule 11 when there is none.
    async fn ask(&self, request: SigninRequest) -> Out {
        let operation = request.operation();
        let socket = self.signin.daemon_socket.clone();
        let answer = daemon::ask(socket, DaemonRequest::Signin(request))
            .await
            .and_then(|value| serde_json::from_value(value).map_err(DaemonError::Unreadable));
        match answer {
            Ok(answer) => Out::of(answer),
            Err(error) => {
                self.journal.write(
                    Level::Warn,
                    "daemon_away",
                    &[
                        ("request", &self.id.to_string()),
                        ("route", operation),
                        ("error", &error.to_string()),
                    ],
                );
                refusal(&error)
            }
        }
    }
}

/// The 503 for a daemon that gave no answer; a refusal with a code of the catalogue is told with that code.
fn refusal(error: &DaemonError) -> Out {
    let body = match error {
        DaemonError::Protocol => hello::refusal(true),
        DaemonError::Refused { code, error } if code != DAEMON_PROTOCOL => {
            dumps::value(&json!({ "code": code, "error": error }))
        }
        DaemonError::Refused { .. }
        | DaemonError::Away(_)
        | DaemonError::Unreadable(_)
        | DaemonError::TooLong => hello::refusal(false),
    };
    Out {
        status: 503,
        body,
        cookie: None,
        retry_after: None,
        close: false,
    }
}

/// The value of the session cookie, as `_token` reads it; None when there is none or it is longer than a line may carry.
pub(super) fn session_cookie(headers: &HeaderMap) -> Option<Presented> {
    header_text(headers, COOKIE)
        .split(';')
        .filter_map(|part| python_strip(part).split_once('='))
        .find(|(name, _)| *name == COOKIE_NAME)
        .and_then(|(_, value)| Presented::new(value))
}

/// The `X-CSRF-Token` header.
pub(super) fn csrf(headers: &HeaderMap) -> Option<Presented> {
    Presented::new(header_text(headers, "x-csrf-token"))
}

/// A short browser name from the User-Agent (`_ua`); never the header itself.
fn browser(headers: &HeaderMap) -> String {
    let agent = header_text(headers, USER_AGENT);
    [
        ("Firefox/", "Firefox"),
        ("Edg/", "Edge"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
        ("curl/", "curl"),
    ]
    .iter()
    .find(|(needle, _)| agent.contains(needle))
    .map_or("other", |(_, name)| name)
    .to_string()
}

async fn get(route: Route, headers: &HeaderMap, asked: &Asker<'_>) -> Out {
    let Some(cookie) = session_cookie(headers) else {
        return Out::not_signed_in();
    };
    asked
        .ask(if route == Route::Session {
            SigninRequest::Session { cookie }
        } else {
            SigninRequest::Sessions { cookie }
        })
        .await
}

/// The answer as `_json` and `_cookie` write it.
fn respond(out: Out, is_https: bool) -> Response<Body> {
    let status = StatusCode::from_u16(out.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = reply::answer(
        status,
        "application/json",
        Bytes::from(out.body.into_bytes()),
        HeaderValue::from_static(reply::CSP),
        is_https,
    );
    let headers = response.headers_mut();
    if let Some(cookie) = out.cookie {
        let secure = if is_https { "; Secure" } else { "" };
        let line = format!(
            "{COOKIE_NAME}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{secure}",
            cookie.value.expose(),
            cookie.max_age
        );
        if let Ok(value) = HeaderValue::from_str(&line) {
            headers.append(header::SET_COOKIE, value);
        }
    }
    if let Some(seconds) = out.retry_after {
        headers.append(header::RETRY_AFTER, HeaderValue::from(seconds));
    }
    if out.close {
        headers.insert(CONNECTION, HeaderValue::from_static("close"));
    }
    response
}

/// A request that web-serve.py answers while sign-in is in Rust: its session's `seen` moves on, as `get` of the session store did in
/// Python. Not waited for, and no answer matters; only the routes of the API count, as only they ask for a session.
pub(crate) fn touch(signin: &Signin, request: &Request<impl Sized>, journal: Journal) {
    if !request.uri().path().starts_with("/api/") || is_bearer(request.headers()) {
        return;
    }
    let Some(cookie) = session_cookie(request.headers()) else {
        return;
    };
    let socket = signin.daemon_socket.clone();
    tokio::spawn(async move {
        let asked = daemon::ask_within(
            socket,
            DaemonRequest::Signin(SigninRequest::Touch { cookie }),
            LOOKUP_TIMEOUT,
        )
        .await;
        if let Err(error) = asked {
            journal.write(
                Level::Debug,
                "touch_failed",
                &[("error", &error.to_string())],
            );
        }
    });
}

#[cfg(test)]
mod tests;

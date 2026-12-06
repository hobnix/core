//! The skeleton group in Rust (#1429 step 6, `skeleton` in `webRustRoutes`): the frontend files, `/theme.css`, `/favicon.svg` and
//! `/api/hello`, for GET and HEAD as `do_GET` of scripts/web-serve.py serves them. Each answer asks the daemon for `page` (the accent,
//! the terminal for the policy, the meta); `/api/hello` asks for `facts` too. When the daemon is away (ADR 0037 rule 11) the files come
//! with the meta left empty, the theme and the icon with the default accent, the policy with `connect-src 'self'`, and `/api/hello` is
//! 503 `daemon.away`. A request with `Authorization: Bearer` is forwarded: the token check belongs to the sign-in group.

use super::client::Client;
use super::daemon::{self, DaemonError, LOOKUP_TIMEOUT};
use super::reply::{self, Body};
use super::text::header_text;
use super::{csp, hello, static_files, theme};
use crate::journal::Journal;
use hobnix_core::api::socket::{Fact, PageValues, Request as DaemonRequest};
use hobnix_core::log::Level;
use hyper::body::Bytes;
use hyper::header::{self, AUTHORIZATION, HOST, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use static_files::Found;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the skeleton needs, read once at start.
#[derive(Debug, Clone)]
pub(crate) struct Skeleton {
    /// The frontend files (`HS_WEB_ROOT`).
    pub(crate) root: PathBuf,
    /// The daemon's web socket (`HS_WEB_DAEMON_SOCKET`).
    pub(crate) daemon_socket: PathBuf,
    /// Until when the daemon counts as away after an ask that failed.
    pub(crate) away: Away,
}

/// How long the daemon counts as away after an ask that failed or timed out, without asking again.
const AWAY_FOR: Duration = Duration::from_secs(5);

/// The negative cache: the instant until which the daemon is not asked.
#[derive(Debug, Clone, Default)]
pub(crate) struct Away(Arc<Mutex<Option<Instant>>>);

impl Away {
    /// The daemon failed to answer just now.
    fn set(&self) {
        if let Ok(mut until) = self.0.lock() {
            *until = Some(Instant::now() + AWAY_FOR);
        }
    }

    /// The daemon failed a moment ago: do not ask.
    fn is_set(&self) -> bool {
        self.0
            .lock()
            .is_ok_and(|until| until.is_some_and(|end| Instant::now() < end))
    }
}

/// A route of the skeleton.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Route {
    /// `/api/hello`.
    Hello,
    /// `/theme.css`.
    Theme,
    /// `/favicon.svg`.
    Favicon,
    /// Any other path outside `/api/`, decoded as `_static` decodes it.
    Static(String),
}

/// The route of `request` when the skeleton answers it; None to forward it. Only the origin form is taken (another form, or a path
/// that Python would read as a host name, stays with web-serve.py), and a path with NUL, which Python cannot look up.
pub(crate) fn route<B>(request: &Request<B>) -> Option<Route> {
    if ![Method::GET, Method::HEAD].contains(request.method()) {
        return None;
    }
    let bearer = header_text(request.headers(), AUTHORIZATION);
    if bearer
        .get(..7)
        .is_some_and(|start| start.eq_ignore_ascii_case("bearer "))
    {
        return None;
    }
    let uri = request.uri();
    let path = uri.path();
    if uri.scheme().is_some()
        || uri.authority().is_some()
        || !path.starts_with('/')
        || path.starts_with("//")
    {
        return None;
    }
    match path {
        "/api/hello" => Some(Route::Hello),
        "/theme.css" => Some(Route::Theme),
        "/favicon.svg" => Some(Route::Favicon),
        _ if path.starts_with("/api/") => None,
        _ => Some(static_files::unquote(path))
            .filter(|decoded| !decoded.contains('\0'))
            .map(Route::Static),
    }
}

/// The page values, or why there are none. Not asked while the daemon counts as away; a failed ask starts that time.
async fn page(skeleton: &Skeleton) -> Result<PageValues, DaemonError> {
    if skeleton.away.is_set() {
        return Err(DaemonError::Away(std::io::Error::other(
            "asked a moment ago, no answer",
        )));
    }
    let socket = skeleton.daemon_socket.clone();
    let value = daemon::ask_within(socket, DaemonRequest::Page, LOOKUP_TIMEOUT).await;
    let page =
        value.and_then(|value| serde_json::from_value(value).map_err(DaemonError::Unreadable));
    note_away(skeleton, &page);
    page
}

/// The facts, or why there are none.
async fn facts(skeleton: &Skeleton) -> Result<Vec<Fact>, DaemonError> {
    let socket = skeleton.daemon_socket.clone();
    let value = daemon::ask_within(socket, DaemonRequest::Facts, LOOKUP_TIMEOUT).await;
    let facts =
        value.and_then(|value| serde_json::from_value(value).map_err(DaemonError::Unreadable));
    note_away(skeleton, &facts);
    facts
}

/// A daemon that cannot be reached (no answer in time, a broken connection) is not asked again for [`AWAY_FOR`].
fn note_away<T>(skeleton: &Skeleton, answer: &Result<T, DaemonError>) {
    if matches!(answer, Err(DaemonError::Away(_))) {
        skeleton.away.set();
    }
}

/// The headers every answer of one request shares.
struct Reply {
    csp: HeaderValue,
    is_https: bool,
}

impl Reply {
    fn make(
        &self,
        status: StatusCode,
        content_type: &'static str,
        body: Vec<u8>,
    ) -> Response<Body> {
        reply::answer(
            status,
            content_type,
            Bytes::from(body),
            self.csp.clone(),
            self.is_https,
        )
    }
}

/// The line for a daemon that did not answer `what`.
fn away(journal: Journal, id: u64, what: &str, error: &DaemonError, level: Level) {
    journal.write(
        level,
        "daemon_away",
        &[
            ("request", &id.to_string()),
            ("route", what),
            ("error", &error.to_string()),
        ],
    );
}

/// One request of the skeleton.
pub(crate) async fn serve<B>(
    route: Route,
    request: &Request<B>,
    client: &Client,
    skeleton: &Skeleton,
    journal: Journal,
    id: u64,
) -> Response<Body> {
    let values = page(skeleton).await;
    let level = if route == Route::Hello {
        Level::Warn
    } else {
        Level::Debug
    };
    if let Err(error) = &values {
        away(journal, id, "page", error, level);
    }
    let values = values.as_ref().ok();
    let host = header_text(request.headers(), HOST);
    let policy = csp::policy(
        &host,
        client.is_https,
        values.is_some_and(|page| page.terminal),
    );
    let reply = Reply {
        csp: HeaderValue::from_str(&policy).unwrap_or(HeaderValue::from_static(reply::CSP)),
        is_https: client.is_https,
    };
    let accent = values.map_or(theme::DEFAULT_ACCENT, |page| page.accent.as_str());
    match route {
        Route::Theme => no_cache(
            reply.make(
                StatusCode::OK,
                "text/css; charset=utf-8",
                theme::theme_css(accent).into_bytes(),
            ),
            "no-cache",
        ),
        Route::Favicon => no_cache(
            reply.make(
                StatusCode::OK,
                "image/svg+xml",
                theme::favicon_svg(accent).into_bytes(),
            ),
            "no-cache",
        ),
        Route::Hello => hello_answer(values, skeleton, &reply, journal, id).await,
        Route::Static(path) => static_answer(path, values, skeleton, &reply, journal, id).await,
    }
}

/// `/api/hello`: the page and the facts, or 503 when the daemon is away.
async fn hello_answer(
    values: Option<&PageValues>,
    skeleton: &Skeleton,
    reply: &Reply,
    journal: Journal,
    id: u64,
) -> Response<Body> {
    let ready = match values {
        Some(page) => facts(skeleton).await.map(|facts| (page, facts)),
        None => Err(DaemonError::Away(std::io::Error::other("no page values"))),
    };
    match ready {
        Ok((page, facts)) => reply.make(
            StatusCode::OK,
            "application/json",
            hello::hello(page, &facts).into_bytes(),
        ),
        Err(error) => {
            if values.is_some() {
                away(journal, id, "facts", &error, Level::Warn);
            }
            let is_protocol = matches!(error, DaemonError::Protocol);
            reply.make(
                StatusCode::SERVICE_UNAVAILABLE,
                "application/json",
                hello::refusal(is_protocol).into_bytes(),
            )
        }
    }
}

/// A frontend file, with the meta put into `index.html`.
async fn static_answer(
    path: String,
    values: Option<&PageValues>,
    skeleton: &Skeleton,
    reply: &Reply,
    journal: Journal,
    id: u64,
) -> Response<Body> {
    let root = skeleton.root.clone();
    let found = tokio::task::spawn_blocking(move || static_files::find(&root, &path)).await;
    let missing =
        |text: &'static [u8]| reply.make(StatusCode::NOT_FOUND, "application/json", text.to_vec());
    match found {
        Ok(Found::File {
            data,
            content_type,
            is_index,
            is_asset,
        }) => {
            let data = match values.filter(|_| is_index) {
                Some(page) => static_files::with_meta(&data, &hello::meta_tag(page)),
                None => data,
            };
            let cache = if is_asset {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            no_cache(reply.make(StatusCode::OK, content_type, data), cache)
        }
        Ok(Found::NotBuilt) => missing(br#"{"error": "the frontend is not built"}"#),
        Ok(Found::Missing) => missing(br#"{"error": "not found"}"#),
        Err(joined) => {
            journal.write(
                Level::Error,
                "static_failed",
                &[("request", &id.to_string()), ("error", &joined.to_string())],
            );
            missing(br#"{"error": "not found"}"#)
        }
    }
}

/// `response` with the second `Cache-Control` that `_static`, `/theme.css` and `/favicon.svg` send after the `no-store` of `_headers`.
fn no_cache(mut response: Response<Body>, value: &'static str) -> Response<Body> {
    response
        .headers_mut()
        .append(header::CACHE_CONTROL, HeaderValue::from_static(value));
    response
}

#[cfg(test)]
mod tests;

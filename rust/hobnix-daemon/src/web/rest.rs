//! The small routes of the web interface in Rust (#1433 step 1, `rest` in `webRustRoutes`): `GET /api/settings-layout`, `GET` and
//! `POST /api/changes/seen` and `POST /api/unlock` of `scripts/web-serve.py`. A get needs a session cookie (401); a post follows the order of `do_POST`: the origin,
//! a session cookie, a JSON object, with the 401 or 403 of the gate first even for a bad body. The daemon decides the rest. A request with
//! `Authorization: Bearer` stays with web-serve.py.

use super::changes::{Asked, Changes};
use super::client::Client;
use super::daemon::DaemonError;
use super::reads::query::parse_qs;
use super::reads::{refusal_response, respond};
use super::reply;
use super::reply::Body;
use super::signin::body::{Parsed, json_body, read_body, same_origin};
use super::signin::{csrf, session_cookie};
use super::static_files::unquote;
use super::text::is_bearer;
use crate::journal::Journal;
use hobnix_core::api::socket::{
    BoardRequest, ChangeOutcome, Credential, FileOutcome, FileRequest, FileRoute, PairRequest,
    Presented, Request as DaemonRequest, RestRequest, RestRoute,
};
use hobnix_core::pair::unb64;
use hyper::body::Bytes;
use hyper::header::{HeaderName, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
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
    /// `POST /api/unlock`.
    Unlock,
    /// `GET /api/board`: the tiles of the dashboard; a session is not needed (the daemon decides).
    Board,
    /// `GET /api/poster/<file>`: a picture the web interface drew; a session is needed.
    Poster,
    /// `GET /api/pkg/asset/<repo>/<name>/<file>`: the icon or a screenshot of a package; a session is needed.
    PkgAsset,
    /// `GET /api/docs/...`: the guides (the index, a page, a search); a session and the capability `docs` are needed.
    Docs,
    /// `POST /api/remote/claim`: the giving side of a code pairing. No session: the code is the credential.
    PairClaim,
    /// `POST /api/remote/push`: the receiving side of the reverse pairing.
    PairPush,
}

/// The route of `request` when this group answers it.
pub(crate) fn verb<B>(request: &Request<B>) -> Option<Verb> {
    let uri = request.uri();
    if uri.scheme().is_some() || uri.authority().is_some() || is_bearer(request.headers()) {
        return None;
    }
    let reading = [Method::GET, Method::HEAD].contains(request.method());
    let posting = request.method() == Method::POST;
    if reading && uri.path().starts_with("/api/poster/") {
        return Some(Verb::Poster);
    }
    if reading && uri.path().starts_with("/api/pkg/asset/") {
        return Some(Verb::PkgAsset);
    }
    if reading && uri.path().starts_with("/api/docs/") {
        return Some(Verb::Docs);
    }
    match uri.path() {
        "/api/settings-layout" if reading => Some(Verb::SettingsLayout),
        "/api/changes/seen" if reading => Some(Verb::ChangesSeen),
        "/api/board" if reading => Some(Verb::Board),
        "/api/changes/seen" if posting => Some(Verb::ChangesSeenSet),
        "/api/unlock" if posting => Some(Verb::Unlock),
        "/api/remote/claim" if posting => Some(Verb::PairClaim),
        "/api/remote/push" if posting => Some(Verb::PairPush),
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
    match verb {
        Verb::SettingsLayout => read(&asked, headers, RestRoute::SettingsLayout, client).await,
        Verb::ChangesSeen => read(&asked, headers, RestRoute::ChangesSeen, client).await,
        Verb::Board => {
            // with a session or without: the daemon decides, from the setting and the address
            let board = DaemonRequest::Board(BoardRequest {
                credential: session_cookie(headers)
                    .map(|token| Credential::Cookie { token, csrf: None }),
                client: client.address.clone(),
            });
            answered(&asked, board, client).await
        }
        Verb::Poster => {
            let name = unquote(
                parts
                    .uri
                    .path()
                    .strip_prefix("/api/poster/")
                    .unwrap_or_default(),
            );
            file(&asked, headers, FileRoute::Poster { name }, client).await
        }
        Verb::PkgAsset => {
            let route = asset_route(parts.uri.path());
            file(&asked, headers, route, client).await
        }
        Verb::Docs => {
            let route = docs_route(parts.uri.path(), parts.uri.query().unwrap_or_default());
            file(&asked, headers, route, client).await
        }
        Verb::ChangesSeenSet | Verb::Unlock => post(&asked, verb, headers, incoming, client).await,
        Verb::PairClaim | Verb::PairPush => {
            // no session and no origin: the body is read (4096 bytes at most) and goes to the daemon as it came
            let raw = read_body(headers, incoming, MAX_BODY).await;
            let pairing = DaemonRequest::Pair(PairRequest {
                client: client.address.clone(),
                accept: verb == Verb::PairPush,
                body: raw.and_then(|bytes| String::from_utf8(bytes.to_vec()).ok()),
            });
            answered(&asked, pairing, client).await
        }
    }
}

/// A get: a session cookie, then the daemon.
async fn read(
    asked: &Asked<'_>,
    headers: &hyper::HeaderMap,
    route: RestRoute,
    client: &Client,
) -> Response<Body> {
    let Some(token) = session_cookie(headers) else {
        return respond(401, &json!({"error": "not signed in"}), &[], client);
    };
    let credential = Credential::Cookie { token, csrf: None };
    answered(asked, line(credential, client, route), client).await
}

/// A file: a session cookie (401), then the daemon, whose bytes come as base64 in the reply.
async fn file(
    asked: &Asked<'_>,
    headers: &hyper::HeaderMap,
    route: FileRoute,
    client: &Client,
) -> Response<Body> {
    let Some(token) = session_cookie(headers) else {
        return respond(401, &json!({"error": "not signed in"}), &[], client);
    };
    let request = DaemonRequest::File(FileRequest {
        credential: Credential::Cookie { token, csrf: None },
        client: client.address.clone(),
        route,
    });
    let answer = asked
        .ask(request)
        .await
        .and_then(|value| serde_json::from_value(value).map_err(DaemonError::Unreadable));
    match answer {
        Ok(FileOutcome::File {
            content_type,
            headers: more,
            data,
        }) => match (static_type(&content_type), unb64(&data)) {
            (Some(kind), Some(bytes)) => bytes_response(kind, &more, bytes, client),
            _ => respond(
                502,
                &json!({"error": "the file is not readable"}),
                &[],
                client,
            ),
        },
        Ok(FileOutcome::Answer { code, body }) => respond(code, &body, &[], client),
        Ok(FileOutcome::Refused { refusal }) => refusal_response(refusal, client),
        Err(error) => asked.failed(&error),
    }
}

/// The route of a path under `/api/docs/`, as `_docs` reads it: `index`, `page/<lang>/<slug>` (each part percent-decoded), `search` with
/// the first `q` and `lang` of the query; anything else the daemon answers `unknown` after the gates.
fn docs_route(path: &str, query: &str) -> FileRoute {
    let rest = path.strip_prefix("/api/docs/").unwrap_or_default();
    if rest == "index" {
        return FileRoute::DocsIndex;
    }
    let parts: Vec<String> = rest.split('/').map(unquote).collect();
    if let [page, lang, slug] = parts.as_slice()
        && page == "page"
    {
        return FileRoute::DocsPage {
            lang: lang.clone(),
            slug: slug.clone(),
        };
    }
    if rest == "search" {
        let pairs = parse_qs(query);
        let first = |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        };
        return FileRoute::DocsSearch {
            text: first("q"),
            lang: first("lang"),
        };
    }
    FileRoute::DocsUnknown
}

/// The route of a path under `/api/pkg/asset/`: the first two parts are the repository and the package, the rest (percent-decoded part by
/// part) is the file. Fewer than three parts name nothing, and the daemon answers 404.
fn asset_route(path: &str) -> FileRoute {
    let rest = path.strip_prefix("/api/pkg/asset/").unwrap_or_default();
    let parts: Vec<String> = rest.split('/').map(unquote).collect();
    let ([repo, name, file @ ..], true) = (parts.as_slice(), parts.len() >= 3) else {
        return FileRoute::PkgAsset {
            repo: String::new(),
            name: String::new(),
            picture: String::new(),
        };
    };
    FileRoute::PkgAsset {
        repo: repo.clone(),
        name: name.clone(),
        picture: file.join("/"),
    }
}

/// The type of a file the daemon may send; anything else is no file of this group.
fn static_type(name: &str) -> Option<&'static str> {
    match name {
        "image/png" => Some("image/png"),
        "image/webp" => Some("image/webp"),
        "image/svg+xml" => Some("image/svg+xml"),
        "application/json" => Some("application/json"),
        "text/markdown; charset=utf-8" => Some("text/markdown; charset=utf-8"),
        _ => None,
    }
}

/// A 200 with `bytes`; the headers of the daemon come after the usual ones, as `_headers` sends its `extra`.
fn bytes_response(
    kind: &'static str,
    extra: &[(String, String)],
    bytes: Vec<u8>,
    client: &Client,
) -> Response<Body> {
    let mut response = reply::answer(
        StatusCode::OK,
        kind,
        Bytes::from(bytes),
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

/// A post with a session, in the order of `do_POST`: the origin, a session cookie, a JSON object (the gate first, even for a bad body).
async fn post<B>(
    asked: &Asked<'_>,
    verb: Verb,
    headers: &hyper::HeaderMap,
    incoming: B,
    client: &Client,
) -> Response<Body>
where
    B: hyper::body::Body + Unpin,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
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
        return asked
            .after_gate(credential, json!({"error": "need a JSON body"}))
            .await;
    };
    let route = if verb == Verb::Unlock {
        RestRoute::Unlock {
            passphrase: body
                .get("passphrase")
                .and_then(Value::as_str)
                .and_then(Presented::new),
        }
    } else {
        RestRoute::ChangesSeenSet {
            rev: body.get("rev").cloned().unwrap_or(Value::Null),
        }
    };
    answered(asked, line(credential, client, route), client).await
}

/// The answer of the daemon as the page gets it; a 429 of the unlock also says `Retry-After` (it is in the body as `retry_after`).
async fn answered(asked: &Asked<'_>, request: DaemonRequest, client: &Client) -> Response<Body> {
    let answer = asked
        .ask(request)
        .await
        .and_then(|value| serde_json::from_value(value).map_err(DaemonError::Unreadable));
    match answer {
        Ok(ChangeOutcome::Answer { code, body }) => {
            let wait = body.get("retry_after").and_then(Value::as_u64);
            let extra: Vec<(String, String)> = wait
                .filter(|_| code == 429)
                .map(|seconds| ("retry-after".to_owned(), seconds.to_string()))
                .into_iter()
                .collect();
            respond(code, &body, &extra, client)
        }
        Ok(ChangeOutcome::Refused { refusal }) => refusal_response(refusal, client),
        Err(error) => asked.failed(&error),
    }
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

//! The answers `hobnixd web` writes itself, with the headers of `_headers` and `_json` in scripts/web-serve.py: JSON, `no-store`,
//! `nosniff`, `no-referrer`, the CSP, and HSTS over HTTPS only.

use hobnix_core::api::API_LEVEL;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::header::{self, HeaderValue};
use hyper::{Response, StatusCode};

/// The body of every answer: streamed from `web-serve.py`, or written here.
pub(crate) type Body = BoxBody<Bytes, hyper::Error>;

/// `CSP` of web-serve.py with `connect-src 'self'`, for the answers that do not ask the daemon (none of them a page); the skeleton's
/// answers name the terminal's WebSocket when it is on (`super::csp`).
pub(crate) const CSP: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; \
                   connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// The 421 of `_host_refused`, as `json.dumps` writes it.
pub(crate) const UNKNOWN_HOST: &str = r#"{"error": "unknown host name", "hint": "set webAllowedHosts (hs config set webAllowedHosts <name>) to let this name in"}"#;

/// The answer when `web-serve.py` cannot be reached. An answer of `hobnixd web` alone, not of the error catalogue: the page shows it as
/// any failed request (the catalogue's `daemon.away` is about the daemon, ADR 0037 rule 11).
pub(crate) const BACKEND_AWAY: &str = r#"{"error": "the web backend is not running"}"#;

/// The server name of web-serve.py (`server_version`), so an answer of Rust looks like the others.
const SERVER: &str = "hs-web";

/// A body of `bytes`.
pub(crate) fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed()
}

/// A JSON answer with `status` and the text `json`. hyper leaves the body out for HEAD and keeps the length.
pub(crate) fn json(status: StatusCode, json: &'static str, is_https: bool) -> Response<Body> {
    let body = Bytes::from_static(json.as_bytes());
    answer(
        status,
        "application/json",
        body,
        HeaderValue::from_static(CSP),
        is_https,
    )
}

/// The body of a stream: what a task puts on the channel goes to the browser, and the end of the channel ends the answer.
pub(crate) struct ChannelBody {
    rx: tokio::sync::mpsc::Receiver<Bytes>,
}

impl hyper::body::Body for ChannelBody {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, Self::Error>>> {
        self.rx
            .poll_recv(cx)
            .map(|chunk| chunk.map(|bytes| Ok(hyper::body::Frame::data(bytes))))
    }
}

/// A server-sent event answer: the headers of `_events` in web-serve.py (`no-cache` after `no-store`, `Connection: close`, no buffering by a
/// proxy), the body is what arrives on `rx`.
pub(crate) fn event_stream(
    rx: tokio::sync::mpsc::Receiver<Bytes>,
    is_https: bool,
) -> Response<Body> {
    let mut response = Response::new(ChannelBody { rx }.map_err(|never| match never {}).boxed());
    let headers = response.headers_mut();
    headers.insert(header::SERVER, HeaderValue::from_static(SERVER));
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.append(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(header::CONNECTION, HeaderValue::from_static("close"));
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    if is_https {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    response
}

/// Names `api-level` on an answer of a public route (ADR 0039 rule 5). Call it only for an answer the daemon gave: a 401 and everything
/// before the sign-in check say nothing about the level.
pub(crate) fn public(mut response: Response<Body>) -> Response<Body> {
    if response.status() != StatusCode::UNAUTHORIZED {
        response
            .headers_mut()
            .insert("x-hs-api-level", HeaderValue::from(API_LEVEL));
    }
    response
}

/// An answer with the headers of `_headers` in their order: type, length, `no-store`, `nosniff`, `no-referrer`, the policy `csp`, HSTS over
/// HTTPS only. A second `Cache-Control` is appended by the caller, as `_headers` sends its `extra` after these.
pub(crate) fn answer(
    status: StatusCode,
    content_type: &'static str,
    body: Bytes,
    csp: HeaderValue,
    is_https: bool,
) -> Response<Body> {
    let length = body.len();
    let mut response = Response::new(full(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::SERVER, HeaderValue::from_static(SERVER));
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY, csp);
    if is_https {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bodies_are_what_json_dumps_writes() {
        let refused: serde_json::Value = serde_json::from_str(UNKNOWN_HOST).unwrap();
        assert_eq!(refused["error"], "unknown host name");
        let away: serde_json::Value = serde_json::from_str(BACKEND_AWAY).unwrap();
        assert_eq!(away["error"], "the web backend is not running");
    }

    #[test]
    fn a_json_answer_has_the_headers_of_web_serve() {
        let response = json(StatusCode::MISDIRECTED_REQUEST, UNKNOWN_HOST, false);
        let headers = response.headers();
        assert_eq!(
            headers[header::CONTENT_LENGTH],
            UNKNOWN_HOST.len().to_string()
        );
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert!(
            headers[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("connect-src 'self';")
        );
        assert!(!headers.contains_key(header::STRICT_TRANSPORT_SECURITY));
        let secure = json(StatusCode::BAD_GATEWAY, BACKEND_AWAY, true);
        assert_eq!(
            secure.headers()[header::STRICT_TRANSPORT_SECURITY],
            "max-age=31536000"
        );
        assert_eq!(
            secure.headers()[header::CONTENT_LENGTH],
            BACKEND_AWAY.len().to_string()
        );
    }
}

//! A small blocking HTTP/1.1 client for the JSON APIs of media servers (Jellyfin, Plex, ...), standard library only.
//!
//! Plain `http://` works. `https://` does NOT: it is refused with [`HttpError::TlsUnsupported`]. The SDK has no TLS stack on purpose:
//! rustls pulls `ring` (C and assembly, a cross C toolchain for `x86_64-unknown-linux-musl`) and about twenty crates, and the core's
//! Nix build of `rust/` could not be checked with it (issue #1131). Integrations are on the same host or the LAN (`api_url` from
//! `hs pkg integrations`), so plain http covers them; for an https-only API put a local TLS-terminating proxy in front.
//!
//! One request per connection (`Connection: close`), `Content-Length` and `chunked` bodies, redirects are not followed, the body is
//! capped at 16 MiB, every step has a timeout.
mod parse;
mod url;

use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::Secret;
use parse::parse_response;
use url::parse_url;

const MAX_BODY: usize = 16 << 20;

/// Why a request failed.
#[non_exhaustive]
#[derive(Debug)]
pub enum HttpError {
    /// The URL is not `http://host[:port]/path`.
    BadUrl(String),
    /// `https://` (see the module text).
    TlsUnsupported,
    /// Connect, read or write failed, or timed out.
    Io(std::io::Error),
    /// The answer is not HTTP/1.x, or is cut off, or too large.
    BadResponse(String),
    /// Not 2xx; the body is kept (cut to 512 characters).
    Status(u16, String),
    /// The body is not JSON.
    Json(serde_json::Error),
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HttpError::BadUrl(url) => write!(f, "bad url: {url}"),
            HttpError::TlsUnsupported => {
                write!(f, "https is not supported by the SDK client")
            }
            HttpError::Io(error) => write!(f, "{error}"),
            HttpError::BadResponse(why) => write!(f, "bad response: {why}"),
            HttpError::Status(code, body) => write!(f, "http {code}: {body}"),
            HttpError::Json(error) => write!(f, "not json: {error}"),
        }
    }
}
impl std::error::Error for HttpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            HttpError::Io(error) => Some(error),
            HttpError::Json(error) => Some(error),
            HttpError::BadUrl(_)
            | HttpError::TlsUnsupported
            | HttpError::BadResponse(_)
            | HttpError::Status(..) => None,
        }
    }
}
impl From<std::io::Error> for HttpError {
    fn from(error: std::io::Error) -> Self {
        HttpError::Io(error)
    }
}

/// An answer of the server.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct Response {
    /// The status code (`200`).
    pub status: u16,
    /// Header names lower-cased.
    pub headers: Vec<(String, String)>,
    /// The body, at most 16 MiB.
    pub body: Vec<u8>,
}

impl Response {
    /// A response with `status`, `headers` (names are lower-cased here) and `body`; for a test of code that reads one.
    pub fn new(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Self {
        let headers = headers
            .into_iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value))
            .collect();
        Response {
            status,
            headers,
            body,
        }
    }
    /// The first header called `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        let wanted = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(header_name, _)| *header_name == wanted)
            .map(|(_, value)| value.as_str())
    }
    /// The body as text (invalid UTF-8 is replaced).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    /// The body as JSON.
    ///
    /// # Errors
    /// [`HttpError::Json`] when the body is not JSON.
    pub fn json(&self) -> Result<Value, HttpError> {
        serde_json::from_slice(&self.body).map_err(HttpError::Json)
    }
    /// `self` for a 2xx status.
    ///
    /// # Errors
    /// [`HttpError::Status`] for every other status, with the first 512 characters of the body.
    pub fn ok(self) -> Result<Response, HttpError> {
        if (200..300).contains(&self.status) {
            Ok(self)
        } else {
            let excerpt: String = self.text().chars().take(512).collect();
            Err(HttpError::Status(self.status, excerpt))
        }
    }
}

/// The value of a request header. Made from a `String`, a `&str` or a [`Secret`]; never printed (it can be the integration key).
#[derive(Clone)]
pub struct HeaderValue(String);

impl std::fmt::Debug for HeaderValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

impl From<String> for HeaderValue {
    fn from(value: String) -> Self {
        HeaderValue(value)
    }
}
impl From<&String> for HeaderValue {
    fn from(value: &String) -> Self {
        HeaderValue(value.clone())
    }
}
impl From<&str> for HeaderValue {
    fn from(value: &str) -> Self {
        HeaderValue(value.to_owned())
    }
}
impl From<Secret> for HeaderValue {
    fn from(value: Secret) -> Self {
        HeaderValue(value.expose().to_owned())
    }
}
impl From<&Secret> for HeaderValue {
    fn from(value: &Secret) -> Self {
        HeaderValue(value.expose().to_owned())
    }
}

/// A blocking client: a timeout and headers sent with every request.
#[derive(Clone)]
pub struct Client {
    timeout: Duration,
    headers: Vec<(String, HeaderValue)>,
}

/// Header names only: a value can be the integration key.
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("Client")
            .field("timeout", &self.timeout)
            .field("headers", &names)
            .finish()
    }
}

impl Default for Client {
    fn default() -> Self {
        Client {
            timeout: Duration::from_secs(10),
            headers: Vec::new(),
        }
    }
}

impl Client {
    /// A client with a 10 s timeout and no headers.
    pub fn new() -> Self {
        Self::default()
    }
    /// Timeout for the connect and for each read and write (default 10 s).
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    /// A header sent with every request, e.g. the key header from the integration listing with the key as a [`Secret`]. A line break in
    /// it is refused when sending.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<HeaderValue>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
    /// GET and parse the body as JSON.
    ///
    /// # Errors
    /// As [`Client::request`]; also [`HttpError::Status`] for a status that is not 2xx, and [`HttpError::Json`] when the body is not
    /// JSON.
    pub fn get_json(&self, url: &str) -> Result<Value, HttpError> {
        self.request("GET", url, None)?.ok()?.json()
    }
    /// POST a JSON body and parse the answer as JSON.
    ///
    /// # Errors
    /// As [`Client::get_json`]; [`HttpError::Json`] also when `body` cannot be written as JSON.
    pub fn post_json(&self, url: &str, body: &Value) -> Result<Value, HttpError> {
        let bytes = serde_json::to_vec(body).map_err(HttpError::Json)?;
        self.request("POST", url, Some(&bytes))?.ok()?.json()
    }
    /// GET; any status is an `Ok` response.
    ///
    /// # Errors
    /// As [`Client::request`].
    pub fn get(&self, url: &str) -> Result<Response, HttpError> {
        self.request("GET", url, None)
    }

    /// Send one request; any status is an `Ok` response (use [`Response::ok`] to turn non-2xx into an error).
    ///
    /// # Errors
    /// - [`HttpError::TlsUnsupported`] for an `https://` URL.
    /// - [`HttpError::BadUrl`] when the URL is not `http://host[:port]/path` (a userinfo part, and a space or line break in the path,
    ///   are refused), when a header has a line break and when the host name has no address.
    /// - [`HttpError::Io`] when looking up the host, connecting, writing or reading fails or takes longer than the timeout.
    /// - [`HttpError::BadResponse`] when the answer is not HTTP/1.x, is cut off, has a `Content-Length` or chunk size that cannot be
    ///   read, or has a body over 16 MiB.
    pub fn request(
        &self,
        method: &str,
        url: &str,
        json_body: Option<&[u8]>,
    ) -> Result<Response, HttpError> {
        let (host, port, path) = parse_url(url)?;
        let bad = |text: &str| text.contains(['\r', '\n']);
        if self
            .headers
            .iter()
            .any(|(name, value)| bad(name) || bad(&value.0))
        {
            return Err(HttpError::BadUrl("header with a line break".into()));
        }
        let addr = (host.as_str(), port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| HttpError::BadUrl(format!("no address for {host}")))?;
        let mut stream = TcpStream::connect_timeout(&addr, self.timeout)?;
        stream.set_read_timeout(Some(self.timeout))?;
        stream.set_write_timeout(Some(self.timeout))?;
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nUser-Agent: hobnix-pkg\r\nAccept: application/json\r\nConnection: close\r\n"
        );
        for (name, value) in &self.headers {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(&value.0);
            head.push_str("\r\n");
        }
        if let Some(body) = json_body {
            head.push_str("Content-Type: application/json\r\nContent-Length: ");
            head.push_str(&body.len().to_string());
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes())?;
        if let Some(body) = json_body {
            stream.write_all(body)?;
        }
        let mut raw = Vec::new();
        stream.take(MAX_BODY as u64 + 65536).read_to_end(&mut raw)?;
        parse_response(&raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_does_not_show_header_values() {
        let client = Client::new()
            .header("X-Emby-Token", "key-4f1c9a")
            .header("Accept-Language", "en");
        let debug = format!("{client:?}");
        assert!(!debug.contains("key-4f1c9a"), "{debug}");
        assert!(!debug.contains("\"en\""), "{debug}");
        assert!(debug.contains("X-Emby-Token"), "{debug}");
        assert!(debug.contains("timeout"), "{debug}");
    }
}

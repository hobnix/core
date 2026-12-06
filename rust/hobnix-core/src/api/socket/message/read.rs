//! The `read` line of the socket (#1431 step 3a): `GET /api/sys/<words>` as hobnix-web hands it on, and what hobnixd answers. hobnixd
//! checks the cookie or token, the role of the row and the allowlist; hobnix-web never decides any of it. Every object refuses unknown
//! fields.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{AuthOutcome, Credential};

/// A read of the web interface: the path words after `/api/sys/` and the query string, as the client sent them.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadRequest {
    /// The cookie or token of the request.
    pub credential: Credential,
    /// The client address after the proxy rules (the throttle key).
    pub client: String,
    /// The path segments after `/api/sys/`, decoded; the allowlist decides whether they name a read.
    pub words: Vec<String>,
    /// The query string as (name, value) pairs in the order sent; the first value of a name counts.
    pub query: Vec<(String, String)>,
    /// `?fresh=1`, the refresh button of a page: the script runs now, whatever is cached.
    pub fresh: bool,
}

/// hobnixd's answer to a [`ReadRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "lowercase", deny_unknown_fields)]
pub enum ReadOutcome {
    /// The read ran or was kept: the HTTP answer.
    Answer {
        /// The HTTP status of the answer (200, or 502 and 503 of a read that failed).
        code: u16,
        /// The JSON body.
        body: Value,
        /// Seconds for `X-HS-Age`; None when the answer was just read (no header).
        age: Option<u64>,
        /// The value of `X-HS-Updated`, when the answer comes with one.
        updated: Option<String>,
        /// The value of `X-HS-Status`, when the answer comes with one.
        status: Option<String>,
        /// Further headers as (name, value), such as `Retry-After`.
        headers: Vec<(String, String)>,
    },
    /// The credential or the role was refused: the answer of the `auth` operation (a [`AuthOutcome::Refused`]).
    Refused {
        /// The refusal.
        refusal: AuthOutcome,
    },
    /// No read of the allowlist has these words and values: 404 `unknown`.
    Unknown,
}

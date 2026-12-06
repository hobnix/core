//! The session operations of the socket (#1430 step 4a): sign-in, first setup, sign-out and the session list. hobnix-web has checked
//! the shape of the body (strings where strings belong) and passes the fields on; hobnixd decides, in the order of web-serve.py, and
//! answers with the HTTP status and body the browser gets ([`SigninAnswer`]).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::signin::{Password, Presented};

/// A session operation: `{"op": "login", ...}`. Every variant refuses unknown fields.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum SigninRequest {
    /// `POST /api/login`.
    Login {
        /// `domain` or `local`, as sent.
        realm: String,
        /// The user name as sent.
        user: String,
        /// The password (at most 256 characters: a longer one is the 400 of the form, before the throttle, as in web-serve.py).
        password: Password,
        /// The client address after the proxy rules (ADR 0037 rule 3).
        client: String,
        /// The short browser name.
        ua: String,
        /// The `hs_session` cookie that came with the request; it ends (no session fixation).
        #[serde(default)]
        cookie: Option<Presented>,
    },
    /// `POST /api/setup`.
    Setup {
        /// The code from the console.
        token: Presented,
        /// The new password; checked after the throttle, so a long one is a [`Presented`] here.
        password: Presented,
        /// The client address.
        client: String,
        /// The short browser name.
        ua: String,
        /// The cookie that came with the request; it ends.
        #[serde(default)]
        cookie: Option<Presented>,
    },
    /// `POST /api/logout`.
    Logout {
        /// The cookie, if any.
        #[serde(default)]
        cookie: Option<Presented>,
        /// The `X-CSRF-Token` header, if any.
        #[serde(default)]
        csrf: Option<Presented>,
    },
    /// `GET /api/session`.
    Session {
        /// The cookie.
        cookie: Presented,
    },
    /// `GET /api/sessions`.
    Sessions {
        /// The cookie.
        cookie: Presented,
    },
    /// `POST /api/sessions/end`.
    SessionsEnd {
        /// The cookie.
        cookie: Presented,
        /// The `X-CSRF-Token` header.
        #[serde(default)]
        csrf: Option<Presented>,
        /// The `id` of the body when it is a string.
        #[serde(default)]
        id: Option<String>,
        /// The client address, for the log.
        client: String,
    },
    /// `POST /api/sessions/end-others`.
    SessionsEndOthers {
        /// The cookie.
        cookie: Presented,
        /// The `X-CSRF-Token` header.
        #[serde(default)]
        csrf: Option<Presented>,
        /// The client address, for the log.
        client: String,
    },
    /// A request that web-serve.py still answers: the session's `seen` moves on, nothing else.
    Touch {
        /// The cookie.
        cookie: Presented,
    },
}

impl SigninRequest {
    /// The name of the operation, for the journal.
    pub fn operation(&self) -> &'static str {
        match self {
            SigninRequest::Login { .. } => "login",
            SigninRequest::Setup { .. } => "setup",
            SigninRequest::Logout { .. } => "logout",
            SigninRequest::Session { .. } => "session",
            SigninRequest::Sessions { .. } => "sessions",
            SigninRequest::SessionsEnd { .. } => "sessions-end",
            SigninRequest::SessionsEndOthers { .. } => "sessions-end-others",
            SigninRequest::Touch { .. } => "touch",
        }
    }
}

/// The operations of [`SigninRequest`], as they are written in `op`.
pub const SIGNIN_OPERATIONS: &[&str] = &[
    "login",
    "setup",
    "logout",
    "session",
    "sessions",
    "sessions-end",
    "sessions-end-others",
    "touch",
];

/// The HTTP answer of a session operation, the `value` of [`Reply::Ok`](super::Reply::Ok).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SigninAnswer {
    /// The HTTP status.
    pub status: u16,
    /// The JSON body; the answers of login, setup and session carry `features` (#1430 step 4c).
    pub body: Value,
    /// The `hs_session` cookie to set; an empty value with `max_age` 0 clears it.
    #[serde(default)]
    pub cookie: Option<SetCookie>,
    /// Seconds for `Retry-After` (429 only).
    #[serde(default)]
    pub retry_after: Option<u64>,
}

/// The cookie of a [`SigninAnswer`]; hobnix-web adds `Path`, `HttpOnly`, `SameSite` and `Secure` (ADR 0037 rule 3).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCookie {
    /// The cookie value; empty to clear it.
    pub value: Presented,
    /// `Max-Age` in seconds.
    pub max_age: u64,
}

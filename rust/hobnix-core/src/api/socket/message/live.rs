//! The live-state lines of the socket (#1431 step 6a): `POST /api/live/refresh` and `POST /api/live/sample` of scripts/web-serve.py as
//! hobnix-web hands them on. hobnixd checks the cookie and its CSRF token, then the topics and the numbers; hobnix-web decides nothing.
//! The answer is a [`ChangeOutcome`]: an HTTP status and body, or the refusal of the credential. Every object refuses unknown fields.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{ChangeOutcome, Credential};

/// The answer to a live-state line: the same shape as the answer to a plan or start.
pub type LiveOutcome = ChangeOutcome;

/// `POST /api/live/refresh {topic}`: the topic is read again now.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveRefreshRequest {
    /// The cookie and its CSRF token.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// The `topic` of the body when it is a string; anything else is no topic.
    #[serde(default)]
    pub topic: Option<String>,
}

/// `POST /api/live/sample`: delays the Live state page measured.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveSampleRequest {
    /// The cookie and its CSRF token.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// The `samples` of the body, or the body itself in a list of one (a single `{topic, ms}`); the daemon checks the shape.
    pub samples: Value,
}

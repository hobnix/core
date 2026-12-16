//! The small routes of the web interface that are left (#1433): a page asks for a few facts of the server that only the daemon may read
//! or keep. One request type with the route in it; the answer is a [`ChangeOutcome`], an HTTP status and body, or the refusal of the
//! credential. Every object refuses unknown fields.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Credential, Presented};

/// What a page asks for.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "route", rename_all = "kebab-case", deny_unknown_fields)]
pub enum RestRoute {
    /// `GET /api/settings-layout`: which Settings page shows the options of installed packages.
    SettingsLayout,
    /// `GET /api/changes/seen`: the last revision of the changelog this user has seen.
    ChangesSeen,
    /// `POST /api/unlock {passphrase}`: unlock the storage. The answer is a status and a body `{status, reason}`; a 429 carries `retry_after`
    /// in the body, and hobnix-web writes it as `Retry-After` too.
    Unlock {
        /// The `passphrase` of the body when it is a string that fits; anything else is None (the daemon answers 400).
        passphrase: Option<Presented>,
    },
    /// `POST /api/changes/seen {rev}`: the user has seen this revision.
    ChangesSeenSet {
        /// The `rev` of the body as sent; the daemon checks that it is 40 hex digits.
        rev: Value,
    },
}

/// One of the small routes, with the cookie of the session (and the CSRF token of a change).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestRequest {
    /// The cookie of the session and its CSRF token.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// What is asked. (Not flattened: `deny_unknown_fields` does not work with it.)
    pub route: RestRoute,
}

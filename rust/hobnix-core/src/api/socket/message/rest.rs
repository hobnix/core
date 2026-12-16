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

/// `POST /api/remote/claim` and `POST /api/remote/push`: another server pairs with this one with a code. No session: the code is the
/// credential. The daemon answers a [`ChangeOutcome`](super::ChangeOutcome) `Answer` with the status and the body of web-serve.py
/// (`{"v": 1, "error": "code.unknown"}` and its two relatives, or what `hs sys remote claim|accept` printed).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairRequest {
    /// The client address after the proxy rules; the door is for servers of the same network.
    pub client: String,
    /// True for `push` (`hs sys remote accept`), false for `claim`.
    pub accept: bool,
    /// The body as it came (it is the associated data of the sealed box); None when it was too long or no text.
    pub body: Option<String>,
}

/// `GET /api/board`: the tiles of the dashboard. A session works; without one the dashboard answers only when the setting `dashboardOpen`
/// is on and the client is on the home network or the tailnet. The answer is a [`ChangeOutcome`](super::ChangeOutcome) `Answer`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardRequest {
    /// The cookie of the session, when the request had one.
    pub credential: Option<Credential>,
    /// The client address after the proxy rules.
    pub client: String,
}

/// A file the browser fetches (`GET /api/poster/<file>`): the bytes come in the reply as base64, so a reply stays one line (ADR 0037).
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "file", rename_all = "kebab-case", deny_unknown_fields)]
pub enum FileRoute {
    /// A picture the web interface drew (`poster-<name>.png`); the name is as the browser sent it after the percent decoding.
    Poster {
        /// The file name; the daemon checks it.
        name: String,
    },
    /// `GET /api/pkg/asset/<repo>/<name>/<file>`: the icon or a screenshot of a package (`hs sys pkg asset`); the daemon checks the names.
    PkgAsset {
        /// The repository as sent.
        repo: String,
        /// The package as sent.
        name: String,
        /// The file as sent: the parts after the name joined by `/`, or empty.
        picture: String,
    },
    /// `GET /api/docs/index`: the index of the guides (needs the capability `docs`).
    DocsIndex,
    /// `GET /api/docs/page/<lang>/<slug>`: one guide as Markdown; the daemon checks both names.
    DocsPage {
        /// The language as sent.
        lang: String,
        /// The page name as sent.
        slug: String,
    },
    /// `GET /api/docs/search?q=&lang=`: the answer is `{"hits": [...]}` as a JSON `Answer`.
    DocsSearch {
        /// The first `q` of the query, or empty.
        text: String,
        /// The first `lang` of the query, or empty.
        lang: String,
    },
    /// Any other path under `/api/docs/`: the same gates, then `{"error": "unknown"}`.
    DocsUnknown,
}

/// A [`FileRoute`] with the cookie of the session.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRequest {
    /// The cookie of the session.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// What is asked.
    pub route: FileRoute,
}

/// hobnixd's answer to a [`FileRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "lowercase", deny_unknown_fields)]
pub enum FileOutcome {
    /// The file: its type, the headers beyond the usual ones, and the bytes as standard base64.
    File {
        /// The `Content-Type`.
        content_type: String,
        /// More headers, name and value.
        headers: Vec<(String, String)>,
        /// The bytes, base64.
        data: String,
    },
    /// No file: the HTTP status and the JSON body.
    Answer {
        /// The HTTP status.
        code: u16,
        /// The JSON body.
        body: Value,
    },
    /// The credential or the role was refused.
    Refused {
        /// The refusal.
        refusal: super::AuthOutcome,
    },
}

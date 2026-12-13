//! The event stream of the socket (#1431 step 6b, ADR 0037 rules 7 and 19): `GET /api/events` and `POST /api/events/subscribe` of
//! scripts/web-serve.py as hobnix-web hands them on. `events` is the first request whose answer is many lines: one [`EventsOpened`], then
//! one [`StreamLine`] per event until either side closes. hobnixd checks the cookie and the topics; hobnix-web decides nothing.
//! Every object refuses unknown fields.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{AuthOutcome, Credential};

/// `GET /api/events`: open a stream.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsRequest {
    /// The cookie of the session.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// The query value `topics` as sent: none when the parameter is absent (every topic, for old clients), a comma separated list otherwise
    /// (empty: no topic).
    #[serde(default)]
    pub topics: Option<String>,
    /// The query value `sid`, the id the page chose for this stream; empty when there is none.
    #[serde(default)]
    pub sid: String,
    /// The header `Last-Event-ID` as sent, empty when there is none.
    #[serde(default)]
    pub last_event_id: String,
}

/// `POST /api/events/subscribe {sid, topics}`: change the topics of an open stream. `sid` and `topics` are the fields of the body as
/// sent, `null` when absent; the daemon checks their shape.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsSubscribeRequest {
    /// The cookie and its CSRF token.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// The `sid` of the body.
    pub sid: Value,
    /// The `topics` of the body: a comma separated string or a list of names.
    pub topics: Value,
}

/// The first line the daemon writes after an [`EventsRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case", deny_unknown_fields)]
pub enum EventsOpened {
    /// The stream is open: [`StreamLine`]s follow.
    Open,
    /// The credential was refused: the answer of the `auth` operation (a [`AuthOutcome::Refused`]).
    Refused {
        /// The refusal.
        refusal: AuthOutcome,
    },
    /// Too many streams are open (503 `too many open streams`).
    Full,
    /// `topics` is not a list of topic names (400).
    BadTopics,
}

/// One line of an open stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
pub enum StreamLine {
    /// A topic has a new generation.
    Changed {
        /// The topic, by the name a page knows it by.
        topic: String,
        /// Its generation.
        generation: i64,
    },
    /// A row of the event log, as the page gets it (`id`, `time`, `source`, `kind`, `subject`, `level`, `text`, `payload`).
    Domain {
        /// The row.
        row: Value,
    },
    /// What the stream held was dropped or cannot be replayed: the page reads again.
    Resync,
    /// The collector stopped.
    Down,
    /// The collector is back.
    Up,
    /// Nothing happened for a while: a sign of life.
    Beat,
}

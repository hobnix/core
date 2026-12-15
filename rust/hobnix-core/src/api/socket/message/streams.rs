//! The follow streams of the socket (#1432): the lines of a job, a log or the network map as they come. Like `events`, a request whose
//! answer is many lines: one [`StreamOpened`], then one line per item until either side closes. hobnixd checks the cookie and the role
//! of the read the stream replaces; hobnix-web decides nothing. Every object refuses unknown fields.

use serde::{Deserialize, Serialize};

use super::{AuthOutcome, Credential};

/// `GET /api/sys/jobs/stream/<unit>?from=<n>`: follow the lines of a job (`hs sys jobs tail`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobStreamRequest {
    /// The cookie of the session.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// The unit of the job as the path gave it, decoded.
    pub unit: String,
    /// The query value `from` as sent (the first line to read); empty when there is none (`0`).
    #[serde(default)]
    pub from: String,
}

/// `GET /api/logs/stream/<kind>?...`: follow a log (`hs sys ... follow`): the system journal, an instance, an app or the event log.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogStreamRequest {
    /// The cookie of the session.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// The kind as the path gave it: `system`, `ct`, `docker` or `events`.
    pub kind: String,
    /// The query as (name, value) pairs in the order sent, a pair with an empty value left out (`parse_qs`); the first value of a name
    /// counts. The daemon checks every value against the pattern of the read it replaces.
    pub query: Vec<(String, String)>,
}

/// `GET /api/netmap/stream`: the counters of the network map as they are sampled.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetmapStreamRequest {
    /// The cookie of the session.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
}

/// The first line the daemon writes after a follow request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case", deny_unknown_fields)]
pub enum StreamOpened {
    /// The stream is open: lines follow.
    Open,
    /// The credential or the role was refused: the answer of the `auth` operation (a [`AuthOutcome::Refused`]).
    Refused {
        /// The refusal.
        refusal: AuthOutcome,
    },
    /// The words name nothing that can be followed (404 `unknown`).
    Unknown,
    /// Too many streams of this kind are open (503).
    Full,
    /// The program that follows could not be started (503 `could not start`).
    Unavailable,
}

/// One line of a followed job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
pub enum JobLine {
    /// The rows of `hs sys jobs tail` (the tab separated fields of each line).
    Rows {
        /// The rows.
        rows: Vec<Vec<String>>,
    },
    /// Nothing happened for a while: a sign of life.
    Beat,
    /// The job ended or the stream is over: the page reads the record.
    End,
}

/// One line of a followed log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
pub enum LogLine {
    /// What the log printed since the last batch (at most 500 lines).
    Lines {
        /// The lines, without their line ends.
        lines: Vec<String>,
    },
    /// Nothing happened for a while: a sign of life.
    Ping,
    /// The log ended (the program that follows it ended).
    End,
}

/// One line of the network map stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
pub enum NetmapLine {
    /// One reading of the counters: when (epoch milliseconds) and the rows `[id, rx, tx]`, totals; `-` is a counter that cannot be read.
    Sample {
        /// When the reading started.
        #[serde(rename = "t")]
        time: i64,
        /// The rows.
        rows: Vec<Vec<String>>,
    },
    /// No new reading for a while: a sign of life.
    Beat,
    /// The stream is over (it is old): the page opens another.
    End,
}

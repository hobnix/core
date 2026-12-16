//! The lines of the socket protocol. The field names of [`PageValues`], [`Domain`] and [`Fact`] are the ones scripts/web-serve.py writes
//! (`_hello_static`, `Facts._read`), so hobnix-web passes them on unchanged (ADR 0037 rule 15).

use std::fmt;

use serde::de::{self, DeserializeOwned, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use super::{DAEMON_PROTOCOL, PROTOCOL};

mod change;
mod events;
mod live;
mod read;
mod rest;
mod session_ops;
mod signin;
mod streams;
mod terminal;

pub use change::{ChangeOutcome, PlanRequest, StartRequest};
pub use events::{EventsOpened, EventsRequest, EventsSubscribeRequest, StreamLine};
pub use live::{LiveOutcome, LiveRefreshRequest, LiveSampleRequest};
pub use read::{ReadOutcome, ReadRequest};
pub use rest::{
    BoardRequest, FileOutcome, FileRequest, FileRoute, PairRequest, RestRequest, RestRoute,
};
pub use session_ops::{SIGNIN_OPERATIONS, SetCookie, SigninAnswer, SigninRequest};
pub use signin::{
    AuthOutcome, AuthRequest, Credential, MAX_PRESENTED, Password, Presented, SecretField,
};
pub use streams::{
    JobLine, JobStreamRequest, LogLine, LogStreamRequest, NetmapLine, NetmapStreamRequest,
    StreamOpened,
};
pub use terminal::{
    TerminalInput, TerminalLine, TerminalOpenRequest, TerminalOpened, TicketOutcome, TicketRequest,
};

/// The first line of both sides. It does not refuse unknown fields: a peer of another version still learns that the protocols differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The protocol number of the side that wrote it.
    pub protocol: u32,
}

impl Hello {
    /// The hello of this version.
    pub fn new() -> Hello {
        Hello { protocol: PROTOCOL }
    }

    /// Whether the peer that wrote this hello speaks this version's protocol; if not, the reply that says so (`daemon.protocol`).
    ///
    /// # Errors
    /// A [`Reply::Error`] with the code `daemon.protocol` when the numbers differ.
    pub fn check(&self) -> Result<(), Reply> {
        if self.protocol == PROTOCOL {
            Ok(())
        } else {
            Err(Reply::Error {
                code: DAEMON_PROTOCOL.to_owned(),
                error: format!("expected protocol {PROTOCOL}, got {}", self.protocol),
            })
        }
    }
}

impl Default for Hello {
    fn default() -> Hello {
        Hello::new()
    }
}

/// What hobnix-web asks hobnixd, one per connection: `{"op": "<name>", <its fields>}`. Later issues add variants. A variant is a defined
/// operation with typed fields, never a command line or a program name (ADR 0037 rule 9); an unknown operation or field is refused.
#[derive(Debug, Serialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Request {
    /// The values the pages need before sign-in: accent, terminal, lock state, domain, local user, setup ([`PageValues`]).
    Page,
    /// The lines next to the sign-in form (a list of [`Fact`]).
    Facts,
    /// Whether a request may run, and as whom ([`AuthRequest`]; hobnixd answers an [`AuthOutcome`]).
    Auth(AuthRequest),
    /// A read of `GET /api/sys/<words>` ([`ReadRequest`]; hobnixd answers a [`ReadOutcome`]).
    Read(ReadRequest),
    /// A plan of `POST /api/plan` ([`PlanRequest`]; hobnixd answers a [`ChangeOutcome`]).
    Plan(PlanRequest),
    /// A start of `POST /api/start` ([`StartRequest`]; hobnixd answers a [`ChangeOutcome`]).
    Start(StartRequest),
    /// A refresh of one live-state topic ([`LiveRefreshRequest`]; hobnixd answers a [`LiveOutcome`]).
    #[serde(rename = "live-refresh")]
    LiveRefresh(LiveRefreshRequest),
    /// Delay samples of the Live state page ([`LiveSampleRequest`]; hobnixd answers a [`LiveOutcome`]).
    #[serde(rename = "live-sample")]
    LiveSample(LiveSampleRequest),
    /// Open an event stream ([`EventsRequest`]; hobnixd answers an [`EventsOpened`], then [`StreamLine`]s).
    Events(EventsRequest),
    /// Change the topics of an open stream ([`EventsSubscribeRequest`]; hobnixd answers a [`ChangeOutcome`]).
    #[serde(rename = "events-subscribe")]
    EventsSubscribe(EventsSubscribeRequest),
    /// Follow a job ([`JobStreamRequest`]; hobnixd answers a [`StreamOpened`], then [`JobLine`]s).
    #[serde(rename = "job-stream")]
    JobStream(JobStreamRequest),
    /// Follow a log ([`LogStreamRequest`]; hobnixd answers a [`StreamOpened`], then [`LogLine`]s).
    #[serde(rename = "log-stream")]
    LogStream(LogStreamRequest),
    /// Follow the counters of the network map ([`NetmapStreamRequest`]; hobnixd answers a [`StreamOpened`], then [`NetmapLine`]s).
    #[serde(rename = "netmap-stream")]
    NetmapStream(NetmapStreamRequest),
    /// A ticket for the browser terminal ([`TicketRequest`]; hobnixd answers a [`TicketOutcome`]).
    #[serde(rename = "terminal-ticket")]
    TerminalTicket(TicketRequest),
    /// Open the terminal a ticket was made for ([`TerminalOpenRequest`]; hobnixd answers a [`TerminalOpened`], then [`TerminalLine`]s,
    /// and reads [`TerminalInput`]s).
    #[serde(rename = "terminal-open")]
    TerminalOpen(TerminalOpenRequest),
    /// One of the small routes that are left ([`RestRequest`]; hobnixd answers a [`ChangeOutcome`]).
    #[serde(rename = "rest")]
    Rest(RestRequest),
    /// The door of the code pairing ([`PairRequest`]; hobnixd answers a [`ChangeOutcome`]).
    #[serde(rename = "pair")]
    Pair(PairRequest),
    /// The tiles of the dashboard ([`BoardRequest`]; hobnixd answers a [`ChangeOutcome`]).
    #[serde(rename = "board")]
    Board(BoardRequest),
    /// A file for the browser ([`FileRequest`]; hobnixd answers a [`FileOutcome`]).
    #[serde(rename = "file")]
    File(FileRequest),
    /// A session operation ([`SigninRequest`]); it writes its own `op`.
    #[serde(untagged)]
    Signin(SigninRequest),
}

impl Request {
    /// The name of the operation, for the journal.
    pub fn operation(&self) -> &'static str {
        match self {
            Request::Page => "page",
            Request::Facts => "facts",
            Request::Signin(request) => request.operation(),
            Request::Auth(_) => "auth",
            Request::Read(_) => "read",
            Request::Plan(_) => "plan",
            Request::Start(_) => "start",
            Request::LiveRefresh(_) => "live-refresh",
            Request::LiveSample(_) => "live-sample",
            Request::Events(_) => "events",
            Request::JobStream(_) => "job-stream",
            Request::LogStream(_) => "log-stream",
            Request::NetmapStream(_) => "netmap-stream",
            Request::TerminalTicket(_) => "terminal-ticket",
            Request::TerminalOpen(_) => "terminal-open",
            Request::Rest(_) => "rest",
            Request::Pair(_) => "pair",
            Request::Board(_) => "board",
            Request::File(_) => "file",
            Request::EventsSubscribe(_) => "events-subscribe",
        }
    }
}

/// The operations without fields, as they are written in `op`.
const OPERATIONS: &[&str] = &["page", "facts"];

/// Read by hand: serde lets a field-less variant of a tagged enum through with any fields, even with `deny_unknown_fields`, and a map
/// keeps the last of two equal keys. Here an unknown field, a repeated key and an unknown operation are refused.
impl<'de> Deserialize<'de> for Request {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Request, D::Error> {
        deserializer.deserialize_map(RequestVisitor)
    }
}

/// Reads the object of a [`Request`] key by key.
struct RequestVisitor;

impl<'de> Visitor<'de> for RequestVisitor {
    type Value = Request;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object with the field op")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Request, A::Error> {
        let mut fields = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if fields.contains_key(&key) {
                return Err(de::Error::custom(format_args!("duplicate field `{key}`")));
            }
            let value: Value = map.next_value()?;
            fields.insert(key, value);
        }
        let op = match fields.get("op") {
            Some(Value::String(op)) => op.clone(),
            Some(_) => return Err(de::Error::custom("op is not a string")),
            None => return Err(de::Error::missing_field("op")),
        };
        match op.as_str() {
            "page" | "facts" => {
                if let Some(key) = fields.keys().find(|key| key.as_str() != "op") {
                    return Err(de::Error::unknown_field(key, &["op"]));
                }
                Ok(if op == "page" {
                    Request::Page
                } else {
                    Request::Facts
                })
            }
            // the fields without `op`: each typed request refuses unknown fields
            "auth" => typed(fields, Request::Auth),
            "read" => typed(fields, Request::Read),
            "plan" => typed(fields, Request::Plan),
            "start" => typed(fields, Request::Start),
            "live-refresh" => typed(fields, Request::LiveRefresh),
            "live-sample" => typed(fields, Request::LiveSample),
            "events" => typed(fields, Request::Events),
            "job-stream" => typed(fields, Request::JobStream),
            "log-stream" => typed(fields, Request::LogStream),
            "netmap-stream" => typed(fields, Request::NetmapStream),
            "terminal-ticket" => typed(fields, Request::TerminalTicket),
            "terminal-open" => typed(fields, Request::TerminalOpen),
            "rest" => typed(fields, Request::Rest),
            "pair" => typed(fields, Request::Pair),
            "board" => typed(fields, Request::Board),
            "file" => typed(fields, Request::File),
            "events-subscribe" => typed(fields, Request::EventsSubscribe),
            // the error of a session operation never quotes a value: a secret field says only how long it may be
            other if SIGNIN_OPERATIONS.contains(&other) => {
                SigninRequest::deserialize(Value::Object(fields))
                    .map(Request::Signin)
                    .map_err(de::Error::custom)
            }
            other => Err(de::Error::unknown_variant(other, OPERATIONS)),
        }
    }
}

/// The request of the fields of one line without its `op`.
fn typed<T: DeserializeOwned, E: de::Error>(
    mut fields: Map<String, Value>,
    wrap: fn(T) -> Request,
) -> Result<Request, E> {
    fields.remove("op");
    T::deserialize(Value::Object(fields))
        .map(wrap)
        .map_err(de::Error::custom)
}

/// The answer of hobnixd to one [`Request`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase", deny_unknown_fields)]
pub enum Reply {
    /// The operation was done; `value` is its answer ([`PageValues`] for `page`, a list of [`Fact`] for `facts`).
    Ok {
        /// The answer of the operation.
        value: Value,
    },
    /// The operation was refused or failed.
    Error {
        /// A code of the catalogue (scripts/lib/error-codes.tsv).
        code: String,
        /// An English sentence for the log; programs act on `code`.
        error: String,
    },
}

/// The answer of `page`: what the static files, `/theme.css`, `/favicon.svg` and the Content-Security-Policy need.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageValues {
    /// The main colour (setting `webAccent`, else the default accent).
    pub accent: String,
    /// Whether the browser terminal is on (setting `webTerminal`); it widens `connect-src` of the Content-Security-Policy.
    pub terminal: bool,
    /// Whether the storage is locked.
    pub locked: bool,
    /// The domain to sign in to; none when the server has no domain.
    pub domain: Option<Domain>,
    /// The name of the local account.
    pub local_user: String,
    /// Whether the first-run setup is open (only whether, never when it ends).
    pub setup_open: bool,
}

/// The domain of the sign-in page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Domain {
    /// Whether a domain sign-in can work now (a domain is set and the storage is open).
    pub available: bool,
    /// The `NetBIOS` name of the domain.
    pub workgroup: String,
    /// The DNS name of the domain.
    pub realm: String,
}

/// One line next to the sign-in form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    /// The colour of its dot: `ok`, `warn` or `off`.
    pub dot: String,
    /// The English line.
    pub text: String,
}

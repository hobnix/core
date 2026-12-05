//! The lines of the socket protocol. The field names of [`PageValues`], [`Domain`] and [`Fact`] are the ones scripts/web-serve.py writes
//! (`_hello_static`, `Facts._read`), so hobnix-web passes them on unchanged (ADR 0037 rule 15).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{DAEMON_PROTOCOL, PROTOCOL};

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
                error: format!(
                    "hobnixd speaks protocol {}, the web service {PROTOCOL}",
                    self.protocol
                ),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", try_from = "Map<String, Value>")]
pub enum Request {
    /// The values the pages need before sign-in: accent, terminal, lock state, domain, local user, setup ([`PageValues`]).
    Page,
    /// The lines next to the sign-in form (a list of [`Fact`]).
    Facts,
}

/// Read by hand: serde lets a field-less variant of a tagged enum through with any fields, even with `deny_unknown_fields`.
impl TryFrom<Map<String, Value>> for Request {
    type Error = String;

    fn try_from(line: Map<String, Value>) -> Result<Request, String> {
        let request = match line.get("op").and_then(Value::as_str) {
            Some("page") => Request::Page,
            Some("facts") => Request::Facts,
            Some(other) => return Err(format!("unknown operation {other:?}")),
            None => return Err("the line has no operation (op)".to_owned()),
        };
        match line.keys().find(|key| *key != "op") {
            Some(key) => Err(format!("unknown field {key:?}")),
            None => Ok(request),
        }
    }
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

//! The lines of one connection of the web socket: how they are read and written, and why a connection ends without an answer.

use super::deadline::Deadline;
use hobnix_core::api::socket::codec::{self, LineError};
use hobnix_core::api::socket::{DAEMON_LINE_TOO_LONG, MAX_LINE, Reply};
use serde::de::DeserializeOwned;
use std::fmt;
use std::io::{self, BufReader, Write};

/// Why a connection ended without an answer to a request.
#[derive(Debug)]
pub(super) enum Refusal {
    /// The connection failed or ended early.
    Io(io::Error),
    /// A line was longer than the protocol allows.
    TooLong,
    /// A line was not the JSON the protocol asks for: no hello, an unknown operation or field.
    Unreadable(serde_json::Error),
    /// The web role speaks another protocol; it was told so (`daemon.protocol`).
    Protocol,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Io(error) => write!(f, "the connection failed: {error}"),
            Refusal::TooLong => f.write_str("a line was too long"),
            Refusal::Unreadable(error) => write!(f, "a line was not understood: {error}"),
            Refusal::Protocol => f.write_str("the web role speaks another protocol"),
        }
    }
}

impl std::error::Error for Refusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Refusal::Io(error) => Some(error),
            Refusal::Unreadable(error) => Some(error),
            Refusal::TooLong | Refusal::Protocol => None,
        }
    }
}

impl From<LineError> for Refusal {
    fn from(error: LineError) -> Refusal {
        match error {
            LineError::TooLong => Refusal::TooLong,
            LineError::Io(error) => Refusal::Io(error),
        }
    }
}

/// The refusal of a request line over [`MAX_REQUEST_LINE`]: a code, not a closed connection (ADR 0037 rule 7).
pub(super) fn too_long() -> Reply {
    Reply::Error {
        code: DAEMON_LINE_TOO_LONG.to_owned(),
        error: "a request line is longer than the daemon reads".to_owned(),
    }
}

/// The connection with the deadline of its current line; the buffer is for reading only, so a line is written past it.
pub(super) type Connection<'stream> = BufReader<Deadline<'stream>>;

pub(super) fn send(
    connection: &mut Connection<'_>,
    value: &impl serde::Serialize,
) -> Result<(), Refusal> {
    let line = codec::write_line(value).map_err(Refusal::Unreadable)?;
    let deadline = connection.get_mut();
    deadline.start_line();
    deadline.write_all(&line).map_err(Refusal::Io)
}

pub(super) fn receive<T: DeserializeOwned>(connection: &mut Connection<'_>) -> Result<T, Refusal> {
    receive_within(connection, MAX_LINE)
}

pub(super) fn receive_within<T: DeserializeOwned>(
    connection: &mut Connection<'_>,
    max: usize,
) -> Result<T, Refusal> {
    connection.get_mut().start_line();
    let line = codec::read_line_within(connection, max)?
        .ok_or_else(|| Refusal::Io(io::Error::from(io::ErrorKind::UnexpectedEof)))?;
    serde_json::from_slice(&line).map_err(Refusal::Unreadable)
}

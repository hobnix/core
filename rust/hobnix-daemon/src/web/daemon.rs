//! The web role's side of the daemon's web socket (`HS_WEB_DAEMON_SOCKET`, ADR 0037 rule 2, #1429 step 5): one connection per request,
//! both hellos, one request, one reply. The route groups that need the daemon (from step 6) ask through [`ask`]; when the daemon is
//! away they answer without it (rule 11).

use hobnix_core::api::socket::codec::{self, LineError};
use hobnix_core::api::socket::{
    DAEMON_LINE_TOO_LONG, DAEMON_PROTOCOL, Hello, MAX_REQUEST_LINE, Reply, Request,
};
use hobnix_core::system::socket;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::fmt;
use std::io::{self, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one request may take in all: `facts` may wait 15 s for `hs sys status`.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a page, a theme or `/api/hello` waits for the daemon's `page` or `facts` before it answers as if the daemon were away.
pub const LOOKUP_TIMEOUT: Duration = Duration::from_secs(2);

/// Why the daemon gave no answer.
#[derive(Debug)]
pub enum DaemonError {
    /// No daemon, a refused connection or one that broke (`daemon.away`).
    Away(io::Error),
    /// The daemon speaks another protocol (`daemon.protocol`).
    Protocol,
    /// The daemon refused the request with a code of the catalogue.
    Refused {
        /// The code.
        code: String,
        /// The daemon's sentence for the log.
        error: String,
    },
    /// A line of the daemon could not be read.
    Unreadable(serde_json::Error),
    /// A line of the daemon was longer than the protocol allows.
    TooLong,
}

impl fmt::Display for DaemonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DaemonError::Away(error) => write!(f, "hobnixd cannot be reached: {error}"),
            DaemonError::Protocol => f.write_str("hobnixd speaks another protocol"),
            DaemonError::Refused { code, error } => write!(f, "hobnixd refused ({code}): {error}"),
            DaemonError::Unreadable(error) => {
                write!(f, "the answer of hobnixd was not understood: {error}")
            }
            DaemonError::TooLong => f.write_str("a line of hobnixd was too long"),
        }
    }
}

impl std::error::Error for DaemonError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DaemonError::Away(error) => Some(error),
            DaemonError::Unreadable(error) => Some(error),
            DaemonError::Protocol | DaemonError::Refused { .. } | DaemonError::TooLong => None,
        }
    }
}

impl From<LineError> for DaemonError {
    fn from(error: LineError) -> DaemonError {
        match error {
            LineError::Io(error) => DaemonError::Away(error),
            LineError::TooLong => DaemonError::TooLong,
        }
    }
}

/// Asks the daemon at `path`; the value of its reply. Blocking, each line within `wait`.
///
/// # Errors
/// [`DaemonError`]: away, another protocol, a refusal or an answer that cannot be read.
pub fn ask_blocking(path: &Path, request: &Request, wait: Duration) -> Result<Value, DaemonError> {
    let stream = socket::connect(path).map_err(DaemonError::Away)?;
    stream
        .set_read_timeout(Some(wait))
        .map_err(DaemonError::Away)?;
    stream
        .set_write_timeout(Some(wait))
        .map_err(DaemonError::Away)?;
    send(&stream, &Hello::new())?;
    send_request(&stream, request)?;
    let mut reader = BufReader::new(&stream);
    let hello: Hello = receive(&mut reader)?;
    hello.check().map_err(|_reply| DaemonError::Protocol)?;
    match receive::<Reply>(&mut reader)? {
        Reply::Ok { value } => Ok(value),
        Reply::Error { code, .. } if code == DAEMON_PROTOCOL => Err(DaemonError::Protocol),
        Reply::Error { code, error } => Err(DaemonError::Refused { code, error }),
    }
}

/// [`ask_blocking`] on the blocking pool, at most [`ASK_TIMEOUT`] in all.
///
/// # Errors
/// As [`ask_blocking`]; a request past the time limit is away.
pub async fn ask(path: PathBuf, request: Request) -> Result<Value, DaemonError> {
    ask_within(path, request, ASK_TIMEOUT).await
}

/// [`ask`] with its own limit `wait` (the route groups use [`LOOKUP_TIMEOUT`]: a page must not wait on a daemon that stalls).
///
/// # Errors
/// As [`ask`].
pub async fn ask_within(
    path: PathBuf,
    request: Request,
    wait: Duration,
) -> Result<Value, DaemonError> {
    let work = tokio::task::spawn_blocking(move || ask_blocking(&path, &request, wait));
    match tokio::time::timeout(wait, work).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(joined)) => Err(DaemonError::Away(io::Error::other(joined))),
        Err(_elapsed) => Err(DaemonError::Away(io::Error::from(io::ErrorKind::TimedOut))),
    }
}

/// The request line; one over [`MAX_REQUEST_LINE`] is not written (the daemon would refuse it): the caller gets the code of that refusal.
fn send_request(mut stream: &UnixStream, request: &Request) -> Result<(), DaemonError> {
    let line = codec::write_line(request).map_err(DaemonError::Unreadable)?;
    if line.len() > MAX_REQUEST_LINE.saturating_add(1) {
        return Err(DaemonError::Refused {
            code: DAEMON_LINE_TOO_LONG.to_string(),
            error: "the request line is longer than the daemon reads".to_string(),
        });
    }
    stream.write_all(&line).map_err(DaemonError::Away)
}

/// Writes `value` as one line of an open connection.
///
/// # Errors
/// [`DaemonError`]: the connection is gone.
pub fn send_line(stream: &UnixStream, value: &impl serde::Serialize) -> Result<(), DaemonError> {
    send(stream, value)
}

fn send(mut stream: &UnixStream, value: &impl serde::Serialize) -> Result<(), DaemonError> {
    let line = codec::write_line(value).map_err(DaemonError::Unreadable)?;
    stream.write_all(&line).map_err(DaemonError::Away)
}

fn receive<T: DeserializeOwned>(reader: &mut BufReader<&UnixStream>) -> Result<T, DaemonError> {
    // a daemon that closes without a line refused the connection (another uid) or stopped
    let line = codec::read_line(reader)?
        .ok_or_else(|| DaemonError::Away(io::Error::from(io::ErrorKind::UnexpectedEof)))?;
    serde_json::from_slice(&line).map_err(DaemonError::Unreadable)
}

/// How long the web side waits for the next line of a stream: the daemon beats every 15 s, so a longer silence is a daemon that is gone.
pub const STREAM_SILENCE: Duration = Duration::from_mins(1);

/// A connection that stays open for many lines (the event stream).
#[derive(Debug)]
pub struct Lines {
    reader: BufReader<UnixStream>,
}

impl Lines {
    /// Another handle to the connection, for a thread that writes lines while this one reads.
    ///
    /// # Errors
    /// No file handle is left.
    pub fn writer(&self) -> io::Result<UnixStream> {
        self.reader.get_ref().try_clone()
    }

    /// The next line as a [`Reply::Ok`] value of type `T`; None when the daemon closed the stream.
    ///
    /// # Errors
    /// [`DaemonError`] for a connection that broke, a line that is too long or not understood, or a refusal.
    pub fn read<T: DeserializeOwned>(&mut self) -> Result<Option<T>, DaemonError> {
        let line = match codec::read_line(&mut self.reader) {
            Ok(Some(line)) => line,
            Ok(None) => return Ok(None),
            Err(error) => return Err(DaemonError::from(error)),
        };
        match serde_json::from_slice::<Reply>(&line).map_err(DaemonError::Unreadable)? {
            Reply::Ok { value } => serde_json::from_value(value)
                .map(Some)
                .map_err(DaemonError::Unreadable),
            Reply::Error { code, error } => Err(DaemonError::Refused { code, error }),
        }
    }
}

/// Opens a stream: both hellos, the request written; the first line is read with [`Lines::read`]. Blocking.
///
/// # Errors
/// [`DaemonError`]: away, another protocol, or a request line that is too long.
pub fn open_lines(path: &Path, request: &Request) -> Result<Lines, DaemonError> {
    open_lines_within(path, request, Some(STREAM_SILENCE))
}

/// [`open_lines`] with its own silence a line may wait for: None waits for ever (a terminal says nothing while nobody types).
///
/// # Errors
/// As [`open_lines`].
pub fn open_lines_within(
    path: &Path,
    request: &Request,
    silence: Option<Duration>,
) -> Result<Lines, DaemonError> {
    let stream = socket::connect(path).map_err(DaemonError::Away)?;
    stream
        .set_read_timeout(silence)
        .map_err(DaemonError::Away)?;
    stream
        .set_write_timeout(Some(ASK_TIMEOUT))
        .map_err(DaemonError::Away)?;
    send(&stream, &Hello::new())?;
    send_request(&stream, request)?;
    let reader = BufReader::new(stream);
    let mut lines = Lines { reader };
    let hello: Hello = {
        let line = codec::read_line(&mut lines.reader)?
            .ok_or_else(|| DaemonError::Away(io::Error::from(io::ErrorKind::UnexpectedEof)))?;
        serde_json::from_slice(&line).map_err(DaemonError::Unreadable)?
    };
    hello.check().map_err(|_reply| DaemonError::Protocol)?;
    Ok(lines)
}

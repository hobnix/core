//! Local sockets (ADR 0036 SA1): the datagram socket of the web server (ADR 0026 decision 9), the poke socket of `hobnixd` (ADR 0041),
//! the notify socket of systemd, and the stream socket that `web-serve.py` answers on behind `hobnix-web` (ADR 0037 rule 2). A datagram
//! here carries no data: it is one short word. The stream socket of `hobnixd` that hobnix-web asks is bound by [`bind_group_listener`].

mod listener;

pub use listener::bind_group_listener;

use super::error::{SystemError, SystemErrorKind, SystemName};
use std::fs::{self, DirBuilder, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The longest word a poke may be; a longer datagram is dropped.
const POKE_WORD_LIMIT: usize = 32;
/// The folder of the poke socket: root only.
const POKE_FOLDER_MODE: u32 = 0o700;
/// The poke socket itself: root only.
const POKE_SOCKET_MODE: u32 = 0o600;

/// Connects to the stream socket at `socket_path` (the legacy web socket of `web-serve.py`). The connect blocks only while the listener's
/// queue is full, so an async caller runs it under `spawn_blocking` with a time limit.
///
/// # Errors
/// When there is no socket, nobody listens, or the caller may not connect.
pub fn connect(socket_path: &Path) -> io::Result<UnixStream> {
    UnixStream::connect(socket_path)
}

/// ADR 0026 decision 9: one datagram `1` to the web server, "look at the counters now". It never blocks and never fails the write: every
/// error is ignored (no socket, nobody listening, a full queue). Gives whether the datagram was handed over.
pub fn poke(socket_path: &Path) -> bool {
    send_word(socket_path, b"1")
}

/// What a poke of `hobnixd` says (ADR 0041): something changed, read it again. A poke never carries the change itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PokeWord {
    /// A job record changed.
    Jobs,
    /// Change counters changed.
    Topics,
}

impl PokeWord {
    /// The word as it goes over the socket.
    pub fn as_str(self) -> &'static str {
        match self {
            PokeWord::Jobs => "jobs",
            PokeWord::Topics => "topics",
        }
    }

    /// The word of a datagram or a command line; None for anything else, a longer text too.
    pub fn parse(bytes: &[u8]) -> Option<PokeWord> {
        if bytes.len() > POKE_WORD_LIMIT {
            return None;
        }
        match bytes {
            b"jobs" => Some(PokeWord::Jobs),
            b"topics" => Some(PokeWord::Topics),
            _ => None,
        }
    }
}

/// One datagram `word` to `hobnixd`, best effort as [`poke`] is: a daemon that is stopped, missing or busy loses the poke, and its
/// periodic look finds the change later. Gives whether the datagram was handed over.
pub fn poke_daemon(socket_path: &Path, word: PokeWord) -> bool {
    send_word(socket_path, word.as_str().as_bytes())
}

fn send_word(socket_path: &Path, word: &[u8]) -> bool {
    let send = || -> io::Result<usize> {
        let socket = UnixDatagram::unbound()?;
        socket.set_nonblocking(true)?;
        socket.send_to(word, socket_path)
    };
    send().is_ok()
}

/// What one look at the poke socket found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Received {
    /// A poke with a word of the list.
    Word(PokeWord),
    /// A datagram with anything else; it was dropped.
    Dropped,
    /// Nothing came within the wait.
    Nothing,
}

/// The bound poke socket of `hobnixd`. The socket file is removed when this is dropped.
#[derive(Debug)]
pub struct PokeSocket {
    socket: UnixDatagram,
    path: PathBuf,
}

impl PokeSocket {
    /// Binds the socket at `path`, root only: its folder is made 0700 when it is missing (systemd makes it for the unit), a socket
    /// left there by an earlier run is replaced, and the socket is 0600. A receive waits at most `wait`.
    ///
    /// # Errors
    /// When the folder cannot be made, another kind of file is in the way, or the socket cannot be bound.
    pub fn bind(path: &Path, wait: Duration) -> Result<PokeSocket, SystemError> {
        let failed = |error: io::Error| bind_error(path, &error).because(error);
        if let Some(folder) = path.parent().filter(|folder| !folder.exists()) {
            DirBuilder::new()
                .recursive(true)
                .mode(POKE_FOLDER_MODE)
                .create(folder)
                .map_err(failed)?;
        }
        match fs::symlink_metadata(path) {
            Ok(found) if found.file_type().is_socket() => fs::remove_file(path).map_err(failed)?,
            Ok(_) => {
                return Err(
                    bind_error(path, &io::Error::from(io::ErrorKind::AlreadyExists))
                        .with_detail("another kind of file is in the way"),
                );
            }
            Err(_) => {}
        }
        let socket = UnixDatagram::bind(path).map_err(failed)?;
        fs::set_permissions(path, Permissions::from_mode(POKE_SOCKET_MODE)).map_err(failed)?;
        socket.set_read_timeout(Some(wait)).map_err(failed)?;
        Ok(PokeSocket {
            socket,
            path: path.to_path_buf(),
        })
    }

    /// Waits for one datagram, at most the wait of [`PokeSocket::bind`]. Blocking.
    ///
    /// # Errors
    /// When the socket fails for another reason than an empty wait.
    pub fn receive(&self) -> Result<Received, SystemError> {
        let mut buffer = [0; POKE_WORD_LIMIT + 1];
        match self.socket.recv(&mut buffer) {
            Ok(length) => Ok(buffer
                .get(..length)
                .and_then(PokeWord::parse)
                .map_or(Received::Dropped, Received::Word)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(Received::Nothing)
            }
            Err(error) => Err(SystemError::new(
                SystemName::Kernel,
                "receive on",
                self.path.display().to_string(),
                SystemErrorKind::Refused,
            )
            .because(error)),
        }
    }
}

impl Drop for PokeSocket {
    fn drop(&mut self) {
        // a file left behind is replaced by the next bind
        fs::remove_file(&self.path).unwrap_or_default();
    }
}

fn bind_error(path: &Path, error: &io::Error) -> SystemError {
    let kind = if error.kind() == io::ErrorKind::NotFound {
        SystemErrorKind::NotFound
    } else {
        SystemErrorKind::Refused
    };
    SystemError::new(SystemName::Kernel, "bind", path.display().to_string(), kind)
}

/// One state line to systemd's notify socket (`sd_notify`, such as `READY=1` or `WATCHDOG=1`), best effort: a socket that is gone loses
/// the line. `socket` is the value of `NOTIFY_SOCKET`; a name that starts with `@` is in the abstract namespace. Gives whether it was
/// handed over.
pub fn notify_systemd(socket: &str, state: &str) -> bool {
    let send = || -> io::Result<usize> {
        let unbound = UnixDatagram::unbound()?;
        unbound.set_nonblocking(true)?;
        match socket.strip_prefix('@') {
            Some(name) => send_abstract(&unbound, name, state.as_bytes()),
            None => unbound.send_to(state.as_bytes(), socket),
        }
    };
    send().is_ok()
}

#[cfg(target_os = "linux")]
fn send_abstract(socket: &UnixDatagram, name: &str, bytes: &[u8]) -> io::Result<usize> {
    use std::os::linux::net::SocketAddrExt;
    let address = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes())?;
    socket.send_to_addr(bytes, &address)
}

#[cfg(not(target_os = "linux"))]
fn send_abstract(_socket: &UnixDatagram, _name: &str, _bytes: &[u8]) -> io::Result<usize> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(test)]
mod tests;

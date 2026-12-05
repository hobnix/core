//! Sockets of other services (ADR 0036 SA1): the datagram socket of the web server, and the socket that `web-serve.py` answers on behind
//! `hobnix-web` (ADR 0037 rule 2).

use std::io;
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::path::Path;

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
    let send = || -> io::Result<usize> {
        let socket = UnixDatagram::unbound()?;
        socket.set_nonblocking(true)?;
        socket.send_to(b"1", socket_path)
    };
    send().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;

    #[test]
    fn a_poke_is_one_datagram_and_nobody_listening_is_no_error() {
        let dir = TempDir::new("socket-poke");
        let path = dir.0.join("live.sock");
        assert!(!poke(&path));
        let server = UnixDatagram::bind(&path).expect("bind");
        assert!(poke(&path));
        let mut got = [0; 16];
        let length = server.recv(&mut got).expect("datagram");
        assert_eq!(got.get(..length), Some(b"1".as_slice()));
    }

    #[test]
    fn a_stream_connect_reaches_a_listener_and_fails_without_one() {
        let dir = TempDir::new("socket-connect");
        let path = dir.0.join("legacy.sock");
        assert!(connect(&path).is_err());
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
        let stream = connect(&path).expect("connect");
        let (_accepted, _) = listener.accept().expect("accept");
        drop(stream);
    }
}

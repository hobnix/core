//! Sockets of other services (ADR 0036 SA1). There is one: the datagram socket of the web server.

use std::os::unix::net::UnixDatagram;
use std::path::Path;

/// ADR 0026 decision 9: one datagram `1` to the web server, "look at the counters now". It never blocks and never fails the write: every
/// error is ignored (no socket, nobody listening, a full queue). Gives whether the datagram was handed over.
pub fn poke(socket_path: &Path) -> bool {
    let send = || -> std::io::Result<usize> {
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
}

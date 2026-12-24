//! A look at an app on this server (ADR 0036 SA1; `scripts/app_health.py`): does a port accept a connection, does a page answer. The caller
//! gives the address, which is always the one Incus reports for the app's own instance; this adapter takes nothing from a manifest. Each look
//! has one deadline for all of it, sends no secret, follows no redirect and reads no more than the first line of the answer.

use std::fmt;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// The most of an answer that is read: the status line must fit in it.
const ANSWER_LIMIT: usize = 4096;

/// What the apps of this server answer.
pub trait Probe: fmt::Debug + Send + Sync {
    /// Read. Whether `port` of `address` accepts a connection within `limit`.
    fn is_port_open(&self, address: &str, port: u16, limit: Duration) -> bool;

    /// Read. Whether `GET <path>` on `port` of `address` is answered within `limit` with a status from 200 to 399 (a redirect is an
    /// answer, it is not followed). A path with a blank or a control character, a status line that is not HTTP and an answer that does
    /// not start within the limit are no.
    fn is_page_answering(&self, address: &str, port: u16, path: &str, limit: Duration) -> bool;
}

/// The [`Probe`] of this machine: plain sockets.
#[derive(Debug)]
pub(crate) struct SocketProbe;

/// The address as a socket address; None when it is no IP address (nothing is looked up by name).
fn socket_of(address: &str, port: u16) -> Option<SocketAddr> {
    address
        .parse::<IpAddr>()
        .ok()
        .map(|ip| SocketAddr::new(ip, port))
}

fn connect(address: &str, port: u16, deadline: Instant) -> Option<TcpStream> {
    let target = socket_of(address, port)?;
    let left = deadline.checked_duration_since(Instant::now())?;
    TcpStream::connect_timeout(&target, left).ok()
}

/// The status of the answer's first line, `HTTP/1.x 200 ...`.
fn status_of(line: &[u8]) -> Option<u16> {
    let text = std::str::from_utf8(line).ok()?;
    let mut words = text.split(' ');
    words
        .next()
        .filter(|version| version.starts_with("HTTP/"))?;
    words.next()?.parse().ok()
}

impl Probe for SocketProbe {
    fn is_port_open(&self, address: &str, port: u16, limit: Duration) -> bool {
        connect(address, port, Instant::now() + limit).is_some()
    }

    fn is_page_answering(&self, address: &str, port: u16, path: &str, limit: Duration) -> bool {
        let path = if path.is_empty() { "/" } else { path };
        if !path.starts_with('/') || path.bytes().any(|byte| byte <= b' ' || byte == 0x7f) {
            return false;
        }
        let deadline = Instant::now() + limit;
        let Some(mut stream) = connect(address, port, deadline) else {
            return false;
        };
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {address}:{port}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
        );
        let mut sent = false;
        let mut answer: Vec<u8> = Vec::new();
        let mut chunk = [0_u8; 512];
        loop {
            let Some(left) = deadline
                .checked_duration_since(Instant::now())
                .filter(|left| !left.is_zero())
            else {
                return false;
            };
            if stream.set_read_timeout(Some(left)).is_err()
                || stream.set_write_timeout(Some(left)).is_err()
            {
                return false;
            }
            if !sent {
                if stream.write_all(request.as_bytes()).is_err() {
                    return false;
                }
                sent = true;
            }
            if let Some(end) = answer.iter().position(|byte| *byte == b'\n') {
                let line = answer.get(..end).unwrap_or_default();
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                return status_of(line).is_some_and(|status| (200..400).contains(&status));
            }
            if answer.len() >= ANSWER_LIMIT {
                return false;
            }
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => return false,
                Ok(count) => answer.extend_from_slice(chunk.get(..count).unwrap_or_default()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    const LIMIT: Duration = Duration::from_millis(600);

    /// Reads the request, writes `what`, waits `then`, closes.
    fn answer(mut stream: TcpStream, what: &[u8], then: Duration) {
        let mut request = [0_u8; 512];
        if stream.read(&mut request).is_ok() && stream.write_all(what).is_ok() {
            thread::sleep(then);
        }
    }

    /// A listener on the loopback that answers each connection with `what`, then waits `then` before it closes.
    fn serve(what: Vec<u8>, then: Duration) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let what = what.clone();
                thread::spawn(move || answer(stream, &what, then));
            }
        });
        port
    }

    fn page(port: u16, path: &str) -> bool {
        SocketProbe.is_page_answering("127.0.0.1", port, path, LIMIT)
    }

    #[test]
    fn a_port_that_accepts_is_open_and_a_closed_one_is_not() {
        let port = serve(Vec::new(), Duration::ZERO);
        assert!(SocketProbe.is_port_open("127.0.0.1", port, LIMIT));
        let closed = TcpListener::bind("127.0.0.1:0")
            .expect("bind")
            .local_addr()
            .expect("address")
            .port();
        assert!(!SocketProbe.is_port_open("127.0.0.1", closed, LIMIT));
    }

    #[test]
    fn a_status_from_200_to_399_is_an_answer_and_a_redirect_is_not_followed() {
        for (line, expected) in [
            ("HTTP/1.1 200 OK", true),
            ("HTTP/1.0 204 No Content", true),
            ("HTTP/1.1 302 Found", true),
            ("HTTP/1.1 399 Odd", true),
            ("HTTP/1.1 400 Bad", false),
            ("HTTP/1.1 404 Not Found", false),
            ("HTTP/1.1 500 Oops", false),
            ("HTTP/1.1 199 Early", false),
        ] {
            let port = serve(
                format!("{line}\r\nLocation: http://elsewhere/\r\n\r\n").into_bytes(),
                Duration::ZERO,
            );
            assert_eq!(page(port, "/"), expected, "{line}");
        }
    }

    #[test]
    fn garbage_a_huge_line_and_a_closed_connection_are_not_answers() {
        for what in [
            b"SSH-2.0-OpenSSH\r\n".to_vec(),
            b"HTTP/1.1 abc\r\n".to_vec(),
            b"HTTP/1.1\r\n".to_vec(),
            vec![b'x'; 64 * 1024],
            vec![0xff, 0xfe, b'\n'],
            Vec::new(),
        ] {
            let port = serve(what, Duration::from_millis(50));
            assert!(!page(port, "/"));
        }
    }

    #[test]
    fn an_answer_that_never_comes_ends_with_the_limit() {
        let port = serve(Vec::new(), Duration::from_secs(5));
        let start = Instant::now();
        assert!(!page(port, "/"));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn an_answer_that_drips_is_cut_at_the_limit() {
        let port = serve(b"HTTP/1.1 2".to_vec(), Duration::from_secs(5));
        let start = Instant::now();
        assert!(!page(port, "/"));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_path_that_is_no_path_is_never_sent() {
        let port = serve(b"HTTP/1.1 200 OK\r\n\r\n".to_vec(), Duration::ZERO);
        for path in ["x", "/a b", "/a\r\nHost: evil", "/a\u{7f}"] {
            assert!(!page(port, path), "{path:?}");
        }
        assert!(page(port, ""));
        assert!(page(port, "/health?x=1"));
    }

    #[test]
    fn only_an_ip_address_is_a_target() {
        assert!(!SocketProbe.is_port_open("localhost", 80, LIMIT));
        assert!(!SocketProbe.is_port_open("", 80, LIMIT));
        assert!(!SocketProbe.is_page_answering("http://127.0.0.1", 80, "/", LIMIT));
    }
}

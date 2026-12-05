use super::*;
use crate::db::tests::TempDir;
use std::os::unix::fs::MetadataExt;

const SHORT: Duration = Duration::from_millis(50);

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

#[test]
fn only_the_words_of_the_list_are_pokes() {
    assert_eq!(PokeWord::parse(b"jobs"), Some(PokeWord::Jobs));
    assert_eq!(PokeWord::parse(b"topics"), Some(PokeWord::Topics));
    for other in [&b""[..], b"Jobs", b"jobs\n", b"1", &[b'j'; 40]] {
        assert_eq!(PokeWord::parse(other), None, "{other:?}");
    }
    assert_eq!(PokeWord::Topics.as_str(), "topics");
}

#[test]
fn the_daemon_socket_is_root_only_and_takes_words() {
    let dir = TempDir::new("socket-daemon");
    let path = dir.0.join("hobnixd").join("poke.sock");
    assert!(!poke_daemon(&path, PokeWord::Jobs));
    let socket = PokeSocket::bind(&path, SHORT).expect("bound");
    let folder = fs::metadata(dir.0.join("hobnixd")).expect("folder");
    assert_eq!(folder.mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(&path).expect("socket").mode() & 0o777, 0o600);
    assert_eq!(socket.receive().expect("a look"), Received::Nothing);
    assert!(poke_daemon(&path, PokeWord::Jobs));
    assert!(send_word(&path, b"restart everything"));
    assert!(poke_daemon(&path, PokeWord::Topics));
    assert_eq!(
        socket.receive().expect("jobs"),
        Received::Word(PokeWord::Jobs)
    );
    assert_eq!(socket.receive().expect("other"), Received::Dropped);
    assert_eq!(
        socket.receive().expect("topics"),
        Received::Word(PokeWord::Topics)
    );
    drop(socket);
    assert!(!path.exists());
}

#[test]
fn a_socket_left_behind_is_replaced_and_another_file_is_not() {
    let dir = TempDir::new("socket-stale");
    let path = dir.0.join("poke.sock");
    let stale = UnixDatagram::bind(&path).expect("stale");
    drop(stale);
    let socket = PokeSocket::bind(&path, SHORT).expect("replaced");
    assert!(poke_daemon(&path, PokeWord::Jobs));
    assert_eq!(
        socket.receive().expect("jobs"),
        Received::Word(PokeWord::Jobs)
    );
    drop(socket);
    fs::write(&path, "not a socket").expect("a file");
    let error = PokeSocket::bind(&path, SHORT).expect_err("in the way");
    assert_eq!(error.kind(), &SystemErrorKind::Refused);
    assert!(path.is_file());
}

#[test]
fn systemd_gets_its_state_line_on_a_path_and_nothing_breaks_without_it() {
    let dir = TempDir::new("socket-notify");
    let path = dir.0.join("notify");
    let name = path.to_str().expect("a path");
    assert!(!notify_systemd(name, "READY=1"));
    let systemd = UnixDatagram::bind(&path).expect("bind");
    assert!(notify_systemd(name, "WATCHDOG=1"));
    let mut got = [0; 32];
    let length = systemd.recv(&mut got).expect("datagram");
    assert_eq!(got.get(..length), Some(b"WATCHDOG=1".as_slice()));
}

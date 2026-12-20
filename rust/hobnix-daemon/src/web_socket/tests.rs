//! The web socket end to end: the client of the web role against [`serve`] on a temporary socket. The uid the socket expects is
//! injected: this process's own, or another one.

use super::*;
use crate::journal::Journal;
use crate::web::daemon::{self, DaemonError};
use hobnix_core::api::socket::{MAX_LINE, MAX_REQUEST_LINE, Request};
use hobnix_core::log::Level;
use hobnix_core::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::watch;

/// A served socket in a temporary folder; the server stops when this is dropped.
struct Served {
    folder: PathBuf,
    socket: PathBuf,
    _stop: watch::Sender<bool>,
}

impl Drop for Served {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

fn host() -> Host {
    let scripts = FakeScripts {
        overview_status: Some((0, "instances\t2\t5\nbackup\tfailed\t-\n")),
        ..FakeScripts::default()
    };
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
}

/// Serves on a new socket; `uid` gives the uid that may connect from this process's own.
fn serve_for(name: &str, uid: impl Fn(u32) -> u32) -> Served {
    serve_with(name, uid, None)
}

/// As [`serve_for`], with `line_wait` for each line instead of the daemon's.
fn serve_with(name: &str, uid: impl Fn(u32) -> u32, line_wait: Option<Duration>) -> Served {
    let folder =
        std::env::temp_dir().join(format!("hobnix-web-socket-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).expect("folder");
    std::fs::write(folder.join("settings").join("webAccent"), "#e11d48\n").expect("accent");
    let own = std::fs::metadata(&folder).expect("meta");
    let user = WebUser {
        uid: uid(own.uid()),
        gid: own.gid(),
    };
    let vars = [
        ("HS_WEB_DAEMON_SOCKET", folder.join("web.sock")),
        ("HS_STATE_DIR", folder.clone()),
        ("HS_LOCKED_MARKER", folder.join("locked")),
    ];
    let settings = Settings::from_vars(|variable| {
        let found = vars.iter().find(|(key, _)| *key == variable);
        match variable {
            "HS_WEB_WORKGROUP" => Some("HOME".to_string()),
            "HS_WEB_REALM" => Some("ad.home.lan".to_string()),
            _ => found.map(|(_, path)| path.display().to_string()),
        }
    })
    .expect("settings");
    let listener = std::os::unix::net::UnixListener::bind(&settings.socket).expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let listener = tokio::net::UnixListener::from_std(listener).expect("tokio");
    let facts = Facts::new(settings.state_db.clone(), settings.facts_ttl, host());
    let exchange = Exchange::new(settings.page.clone(), facts);
    let exchange = Arc::new(match line_wait {
        Some(wait) => exchange.with_line_wait(wait),
        None => exchange,
    });
    let (stop, shutdown) = watch::channel(false);
    tokio::spawn(serve(
        listener,
        user,
        exchange,
        shutdown,
        Journal::new(Level::Error),
    ));
    Served {
        folder,
        socket: settings.socket,
        _stop: stop,
    }
}

/// Writes `bytes` and reads everything the daemon says until it closes, on the blocking pool.
async fn raw(socket: &Path, bytes: Vec<u8>) -> String {
    let socket = socket.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut stream = UnixStream::connect(&socket).expect("connect");
        // the daemon may close before it read everything: then the rest is not written
        stream.write_all(&bytes).unwrap_or_default();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap_or_default();
        answer
    })
    .await
    .expect("joined")
}

#[tokio::test]
async fn page_has_the_field_names_of_hello_static() {
    let served = serve_for("page", |own| own);
    let value = daemon::ask(served.socket.clone(), Request::Page)
        .await
        .expect("page");
    let Value::Object(fields) = &value else {
        panic!("an object: {value}");
    };
    let mut names: Vec<&str> = fields.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "accent",
            "domain",
            "local_user",
            "locked",
            "setup_open",
            "terminal"
        ]
    );
    assert_eq!(value["accent"], "#e11d48");
    assert_eq!(value["locked"], false);
    assert_eq!(value["local_user"], "adminuser");
    assert_eq!(
        value["domain"],
        serde_json::json!({"available": true, "workgroup": "HOME", "realm": "ad.home.lan"})
    );
    std::fs::write(served.folder.join("locked"), "").expect("marker");
    let locked = daemon::ask(served.socket.clone(), Request::Page)
        .await
        .expect("page");
    assert_eq!(locked["locked"], true);
    assert_eq!(locked["domain"]["available"], false);
}

#[tokio::test]
async fn facts_are_the_lines_of_the_status() {
    let served = serve_for("facts", |own| own);
    let value = daemon::ask(served.socket.clone(), Request::Facts)
        .await
        .expect("facts");
    assert_eq!(
        value,
        serde_json::json!([
            {"dot": "ok", "text": "2 of 5 instances running"},
            {"dot": "warn", "text": "The last backup failed"},
        ])
    );
}

#[tokio::test]
async fn another_uid_is_closed_without_a_reply() {
    let served = serve_for("uid", |own| own.wrapping_add(1));
    let refused = daemon::ask(served.socket.clone(), Request::Page).await;
    assert!(matches!(refused, Err(DaemonError::Away(_))), "{refused:?}");
    assert_eq!(
        raw(&served.socket, b"{\"protocol\":1}\n".to_vec()).await,
        ""
    );
}

#[tokio::test]
async fn an_unknown_operation_or_field_gets_no_reply() {
    let served = serve_for("op", |own| own);
    for request in [r#"{"op":"run"}"#, r#"{"op":"page","path":"/"}"#, "not json"] {
        let answer = raw(
            &served.socket,
            format!("{{\"protocol\":1}}\n{request}\n").into_bytes(),
        )
        .await;
        assert_eq!(answer, "{\"protocol\":1}\n", "{request}");
    }
}

/// The hello of a client, then `padding` spaces and a page request.
fn padded(padding: usize) -> Vec<u8> {
    let mut bytes = b"{\"protocol\":1}\n".to_vec();
    bytes.extend(std::iter::repeat_n(b' ', padding));
    bytes.extend_from_slice(b"{\"op\":\"page\"}\n");
    bytes
}

#[tokio::test]
async fn a_hello_over_the_limit_gets_no_reply() {
    let served = serve_for("long-hello", |own| own);
    let mut bytes = vec![b' '; MAX_LINE + 1];
    bytes.extend_from_slice(b"{\"protocol\":1}\n{\"op\":\"page\"}\n");
    assert_eq!(raw(&served.socket, bytes).await, "{\"protocol\":1}\n");
}

#[tokio::test]
async fn a_request_line_longer_than_a_reply_line_is_read_up_to_its_own_limit() {
    let served = serve_for("long-request", |own| own);
    let answer = raw(&served.socket, padded(MAX_LINE + 1)).await;
    assert!(answer.contains("\"status\":\"ok\""), "{answer}");
}

#[tokio::test]
async fn a_request_line_over_its_limit_is_refused_with_a_code() {
    let served = serve_for("too-long-request", |own| own);
    let answer = raw(&served.socket, padded(MAX_REQUEST_LINE + 1)).await;
    assert!(
        answer.ends_with(
            "{\"status\":\"error\",\"code\":\"daemon.line-too-long\",\"error\":\"a request line is longer than the daemon reads\"}\n"
        ),
        "{answer}"
    );
}

/// Writes `bytes` one every 100 ms until the daemon closes.
fn drip(mut writer: &UnixStream, bytes: &[u8]) {
    for byte in bytes {
        if writer.write_all(std::slice::from_ref(byte)).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[tokio::test]
async fn a_line_that_drips_in_is_closed_at_its_deadline() {
    let served = serve_with("drip", |own| own, Some(Duration::from_millis(300)));
    let socket = served.socket.clone();
    let (answer, took) = tokio::task::spawn_blocking(move || {
        let mut stream = UnixStream::connect(&socket).expect("connect");
        let writer = stream.try_clone().expect("clone");
        let started = Instant::now();
        // one byte every 100 ms: each read of the daemon gets a byte long before 300 ms, the whole line does not
        let dripping = std::thread::spawn(move || {
            drip(&writer, b"{\"protocol\":1}\n{\"op\":\"page\"}\n");
        });
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap_or_default();
        let took = started.elapsed();
        dripping.join().expect("drip");
        (answer, took)
    })
    .await
    .expect("joined");
    assert_eq!(answer, "{\"protocol\":1}\n");
    assert!(took < Duration::from_millis(1500), "{took:?}");
}

#[tokio::test]
async fn another_protocol_is_told_daemon_protocol() {
    let served = serve_for("protocol", |own| own);
    let answer = raw(
        &served.socket,
        b"{\"protocol\":2}\n{\"op\":\"page\"}\n".to_vec(),
    )
    .await;
    let lines: Vec<&str> = answer.lines().collect();
    assert_eq!(lines.len(), 2, "{answer}");
    let reply: Value = serde_json::from_str(lines[1]).expect("json");
    assert_eq!(reply["status"], "error");
    assert_eq!(reply["code"], "daemon.protocol");
}

#[tokio::test]
async fn no_daemon_is_away() {
    let away = daemon::ask(PathBuf::from("/nonexistent/web.sock"), Request::Page).await;
    assert!(matches!(away, Err(DaemonError::Away(_))));
}

#[test]
fn the_socket_is_opened_only_when_the_unit_names_it() {
    assert_eq!(Settings::from_vars(|_| None), None);
    let settings = Settings::from_vars(|name| {
        (name == "HS_WEB_DAEMON_SOCKET").then(|| "/run/hobnixd/web.sock".to_string())
    })
    .expect("named");
    assert_eq!(settings.passwd, Path::new("/etc/passwd"));
    assert_eq!(settings.state_db, Path::new("/var/lib/hs/state.db"));
    assert_eq!(settings.facts_ttl, Duration::from_secs(20));
    assert_eq!(
        settings.with_passwd(Path::new("/p")).passwd,
        Path::new("/p")
    );
}

#[tokio::test]
async fn the_event_lines_are_refused_while_signin_is_not_in_the_routes() {
    let served = serve_for("events-off", |own| own);
    let credential = r#""credential":{"kind":"cookie","token":"t"},"client":"192.168.1.5""#;
    for request in [
        format!(r#"{{"op":"events",{credential}}}"#),
        format!(r#"{{"op":"events-subscribe",{credential},"sid":null,"topics":null}}"#),
        format!(r#"{{"op":"job-stream",{credential},"unit":"hs-job","from":""}}"#),
        format!(r#"{{"op":"log-stream",{credential},"kind":"events","query":[]}}"#),
        format!(r#"{{"op":"netmap-stream",{credential}}}"#),
        format!(r#"{{"op":"terminal-ticket",{credential},"target":"host"}}"#),
        format!(r#"{{"op":"terminal-open",{credential},"ticket":"abc"}}"#),
        format!(r#"{{"op":"rest",{credential},"route":{{"route":"changes-seen"}}}}"#),
        r#"{"op":"pair","client":"192.168.1.5","accept":false,"body":"{}"}"#.to_owned(),
    ] {
        let answer = raw(
            &served.socket,
            format!("{{\"protocol\":1}}\n{request}\n").into_bytes(),
        )
        .await;
        assert!(answer.contains("daemon.disabled"), "{request}: {answer}");
    }
}

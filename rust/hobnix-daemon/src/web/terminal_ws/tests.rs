use super::*;
use hobnix_core::log::Level;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::header::{COOKIE, HOST, ORIGIN};
use hyper::service::service_fn;
use std::convert::Infallible;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::mpsc::channel;
use tokio::net::{TcpListener, TcpStream};

const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

fn client() -> Client {
    Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    }
}

fn new_group(name: &str) -> TerminalWs {
    let socket = std::env::temp_dir().join(format!("hobnix-termws-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_file(&socket);
    TerminalWs {
        daemon_socket: socket,
    }
}

/// A daemon on `socket` that answers one request with `first` as the first line, then writes `lines` and tells what it was asked.
fn daemon(socket: &Path, lines: &'static [&'static str]) -> std::sync::mpsc::Receiver<String> {
    let listener = UnixListener::bind(socket).unwrap();
    let (sent, asked) = channel();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let (mut hello, mut request) = (String::new(), String::new());
        reader.read_line(&mut hello).unwrap();
        reader.read_line(&mut request).unwrap();
        sent.send(request).unwrap();
        stream.write_all(b"{\"protocol\":1}\n").unwrap();
        for line in lines {
            stream
                .write_all(format!("{{\"status\":\"ok\",\"value\":{line}}}\n").as_bytes())
                .unwrap();
        }
        // what the web role writes afterwards goes to the test, line by line
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|count| count > 0) {
            if sent.send(line.clone()).is_err() {
                break;
            }
            line.clear();
        }
    });
    asked
}

fn upgrade_request(
    path: &str,
    edit: impl FnOnce(hyper::http::request::Builder) -> hyper::http::request::Builder,
) -> Request<()> {
    let builder = Request::builder()
        .uri(path)
        .header(HOST, "homebox:8480")
        .header(ORIGIN, "http://homebox:8480")
        .header(COOKIE, "hs_session=tok")
        .header(UPGRADE, "websocket")
        .header(CONNECTION, "Upgrade")
        .header("sec-websocket-version", "13")
        .header("sec-websocket-key", KEY);
    edit(builder).body(()).unwrap()
}

/// `request` with the header `name` set to `value`, or removed when there is no value.
fn edited(request: Request<()>, name: &'static str, value: Option<&str>) -> Request<()> {
    let (mut parts, ()) = request.into_parts();
    match value {
        Some(value) => parts.headers.insert(name, value.parse().unwrap()),
        None => parts.headers.remove(name),
    };
    Request::from_parts(parts, ())
}

async fn answered(group: &TerminalWs, request: Request<()>) -> (u16, String) {
    let response = serve(request, &client(), group, Journal::new(Level::Error), 1).await;
    let (head, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        head.status.as_u16(),
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

#[test]
fn the_route_of_the_terminal() {
    let with = |method: Method, path: &str| {
        is_terminal_ws(
            &Request::builder()
                .method(method)
                .uri(path)
                .body(())
                .unwrap(),
        )
    };
    assert!(with(Method::GET, "/api/terminal/ws?ticket=x"));
    assert!(!with(Method::POST, "/api/terminal/ws"));
    assert!(!with(Method::GET, "/api/terminal"));
    assert!(!with(Method::GET, "/api/vmconsole/ws"));
    let bearer = Request::builder()
        .uri("/api/terminal/ws")
        .header("authorization", "Bearer abc")
        .body(())
        .unwrap();
    assert!(!is_terminal_ws(&bearer));
}

#[tokio::test]
async fn a_foreign_or_missing_origin_and_a_bad_handshake_are_answered_before_the_daemon() {
    let group = new_group("gates");
    let good = || upgrade_request("/api/terminal/ws?ticket=t", |builder| builder);
    // no daemon runs: none of these answers may need one
    let foreign = edited(good(), "origin", Some("http://evil.example"));
    assert_eq!(
        answered(&group, foreign).await,
        (403, r#"{"error": "origin"}"#.to_owned())
    );
    assert_eq!(
        answered(&group, edited(good(), "origin", None)).await.0,
        403
    );
    for (name, value) in [
        ("upgrade", "h2c"),
        ("connection", "keep-alive"),
        ("sec-websocket-version", "8"),
        ("sec-websocket-key", "short"),
    ] {
        let (status, body) = answered(&group, edited(good(), name, Some(value))).await;
        assert_eq!(
            (status, body.as_str()),
            (400, r#"{"error": "need a WebSocket upgrade"}"#),
            "{name}"
        );
    }
    let (status, body) = answered(&group, edited(good(), "cookie", None)).await;
    assert_eq!(
        (status, body.as_str()),
        (403, r#"{"error": "ticket"}"#),
        "no cookie"
    );
}

#[tokio::test]
async fn every_refusal_of_the_daemon_has_the_words_of_python() {
    for (opened, status, text) in [
        (
            r#"{"result":"off"}"#,
            403,
            "Switch on the browser terminal under Settings > Users and access.",
        ),
        (r#"{"result":"ticket"}"#, 403, "ticket"),
        (r#"{"result":"locked"}"#, 409, "The storage is locked."),
        (
            r#"{"result":"too-many"}"#,
            429,
            "Too many terminals are open.",
        ),
        (
            r#"{"result":"failed"}"#,
            500,
            "The terminal could not be started.",
        ),
    ] {
        let group = new_group(&format!("refused{status}-{}", text.len()));
        let lines: &'static [&'static str] = Box::leak(Box::new([opened]));
        let asked = daemon(&group.daemon_socket, lines);
        let request = upgrade_request("/api/terminal/ws?ticket=abc&ticket=other", |builder| {
            builder
        });
        let (code, body) = answered(&group, request).await;
        assert_eq!(code, status, "{text}");
        assert_eq!(body, format!(r#"{{"error": "{text}"}}"#));
        let line = asked.recv().unwrap();
        assert!(
            line.contains(r#""op":"terminal-open""#) && line.contains(r#""ticket":"abc""#),
            "{line}"
        );
    }
}

#[tokio::test]
async fn a_daemon_that_is_away_is_a_503() {
    let group = new_group("away");
    let request = upgrade_request("/api/terminal/ws?ticket=abc", |builder| builder);
    assert_eq!(answered(&group, request).await.0, 503);
}

#[test]
fn only_a_resize_with_whole_numbers_is_a_new_size() {
    let size = |text: &str| resize_of(text);
    assert!(matches!(
        size(r#"{"type": "resize", "cols": 100, "rows": 30}"#),
        Some(TerminalInput::Resize {
            columns: 100,
            rows: 30
        })
    ));
    for ignored in [
        "",
        "resize",
        "[1]",
        r#"{"type": "other", "cols": 1, "rows": 1}"#,
        r#"{"type": "resize", "cols": 1.5, "rows": 1}"#,
        r#"{"type": "resize", "cols": true, "rows": 1}"#,
        r#"{"type": "resize", "cols": "80", "rows": 1}"#,
        r#"{"type": "resize", "rows": 1}"#,
    ] {
        assert!(size(ignored).is_none(), "{ignored:?}");
    }
}

/// A masked client frame (the mask is 1 2 3 4).
fn client_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mask = [1_u8, 2, 3, 4];
    let mut frame = vec![0x80 | opcode, 0x80 | u8::try_from(payload.len()).unwrap()];
    frame.extend_from_slice(&mask);
    frame.extend(
        payload
            .iter()
            .zip(mask.iter().cycle())
            .map(|(byte, key)| byte ^ key),
    );
    frame
}

async fn read_exact(stream: &mut TcpStream, count: usize) -> Vec<u8> {
    let mut bytes = vec![0_u8; count];
    tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut bytes))
        .await
        .expect("in time")
        .expect("bytes");
    bytes
}

/// A server of hobnix-web that serves one connection with `serve`, and a page that has done its handshake with it; the head of the answer.
async fn connected(group: &TerminalWs) -> (TcpStream, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let served = group.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let service = service_fn(move |request: Request<Incoming>| {
            let served = served.clone();
            async move {
                Ok::<_, Infallible>(
                    serve(request, &client(), &served, Journal::new(Level::Error), 1).await,
                )
            }
        });
        hyper::server::conn::http1::Builder::new()
            .serve_connection(TokioIo::new(stream), service)
            .with_upgrades()
            .await
            .unwrap();
    });
    let mut page = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let handshake = format!(
        "GET /api/terminal/ws?ticket=abc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         Cookie: hs_session=tok\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: {KEY}\r\n\r\n"
    );
    page.write_all(handshake.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.extend(read_exact(&mut page, 1).await);
    }
    (page, String::from_utf8(head).unwrap().to_ascii_lowercase())
}

#[tokio::test]
async fn a_terminal_speaks_websocket_with_the_page_and_lines_with_the_daemon() {
    let group = new_group("bridge");
    let asked = daemon(
        &group.daemon_socket,
        &[
            r#"{"result":"open"}"#,
            r#"{"event":"output","data":"aGk="}"#,
        ],
    );
    let (mut page, head) = connected(&group).await;
    assert!(head.starts_with("http/1.1 101"), "{head}");
    let accepted = format!("sec-websocket-accept: {}", ACCEPT.to_ascii_lowercase());
    assert!(head.contains(&accepted), "{head}");
    assert!(asked.recv().unwrap().contains(r#""ticket":"abc""#));
    // what the shell printed is a binary frame
    assert_eq!(read_exact(&mut page, 4).await, [0x82, 2, b'h', b'i']);
    // what is typed and a new size reach the daemon as lines
    page.write_all(&client_frame(0x2, b"ls")).await.unwrap();
    let size = client_frame(0x1, br#"{"type":"resize","cols":90,"rows":20}"#);
    page.write_all(&size).await.unwrap();
    page.write_all(&client_frame(0x9, b"ab")).await.unwrap();
    let pong = read_exact(&mut page, 4).await;
    assert_eq!(
        pong,
        [0x8A, 2, b'a', b'b'],
        "a ping is answered with a pong"
    );
    let typed = asked.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(typed.trim_end(), r#"{"event":"input","data":"bHM="}"#);
    let sized = asked.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        sized.trim_end(),
        r#"{"event":"resize","columns":90,"rows":20}"#
    );
    // the page closes: answered with a close frame
    page.write_all(&client_frame(0x8, &[0x03, 0xE8]))
        .await
        .unwrap();
    assert_eq!(read_exact(&mut page, 4).await, [0x88, 2, 0x03, 0xE8]);
}

use super::*;
use hobnix_core::log::Level;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::header::{CONTENT_LENGTH, CONTENT_TYPE, HOST, ORIGIN};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
mod asset;
mod docs;
mod poster;
use std::sync::mpsc::{Receiver, channel};

/// A daemon on `socket` that answers every request with `value` and tells what it was asked.
fn daemon(socket: &Path, value: &'static str) -> Receiver<String> {
    let listener = UnixListener::bind(socket).unwrap();
    let (sent, asked) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut hello, mut line) = (String::new(), String::new());
            reader.read_line(&mut hello).unwrap();
            reader.read_line(&mut line).unwrap();
            sent.send(line).unwrap();
            let reply = format!("{{\"protocol\":1}}\n{{\"status\":\"ok\",\"value\":{value}}}\n");
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    asked
}

fn changes(name: &str) -> Changes {
    let socket = std::env::temp_dir().join(format!("hobnix-rest-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_file(&socket);
    Changes {
        daemon_socket: socket,
    }
}

fn post(path: &str, body: &str) -> Request<Full<Bytes>> {
    Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(HOST, "homebox:8480")
        .header(ORIGIN, "http://homebox:8480")
        .header(CONTENT_TYPE, "application/json")
        .header(CONTENT_LENGTH, body.len())
        .header("cookie", "hs_session=tok")
        .header("x-csrf-token", "c")
        .body(Full::new(Bytes::from(body.to_owned())))
        .unwrap()
}

async fn answered(changes: &Changes, request: Request<Full<Bytes>>) -> (u16, String) {
    let client = Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    };
    let verb = verb(&request).unwrap();
    let response = serve(
        verb,
        request,
        &client,
        &Rest {
            daemon_socket: changes.daemon_socket.clone(),
        },
        Journal::new(Level::Error),
        1,
    )
    .await;
    let (head, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        head.status.as_u16(),
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

const OK: &str = r#"{"result":"answer","code":200,"body":{"rev": "abc"}}"#;

fn get(path: &str, cookie: bool) -> Request<Full<Bytes>> {
    let mut request = Request::builder().uri(path).header(HOST, "homebox:8480");
    if cookie {
        request = request.header("cookie", "hs_session=tok");
    }
    request.body(Full::new(Bytes::new())).unwrap()
}

#[test]
fn the_routes_of_the_group() {
    let route = |method: Method, path: &str| {
        verb(
            &Request::builder()
                .method(method)
                .uri(path)
                .body(())
                .unwrap(),
        )
    };
    assert_eq!(route(Method::GET, "/api/board"), Some(Verb::Board));
    assert_eq!(route(Method::HEAD, "/api/board"), Some(Verb::Board));
    assert_eq!(route(Method::POST, "/api/board"), None);
    assert_eq!(
        route(Method::GET, "/api/settings-layout"),
        Some(Verb::SettingsLayout)
    );
    assert_eq!(
        route(Method::HEAD, "/api/settings-layout"),
        Some(Verb::SettingsLayout)
    );
    assert_eq!(
        route(Method::GET, "/api/changes/seen"),
        Some(Verb::ChangesSeen)
    );
    assert_eq!(
        route(Method::POST, "/api/changes/seen"),
        Some(Verb::ChangesSeenSet)
    );
    assert_eq!(route(Method::POST, "/api/settings-layout"), None);
    assert_eq!(route(Method::GET, "/api/changes"), None);
    assert_eq!(route(Method::PUT, "/api/changes/seen"), None);
    let bearer = Request::builder()
        .uri("/api/changes/seen")
        .header("authorization", "Bearer abc")
        .body(())
        .unwrap();
    assert_eq!(verb(&bearer), None);
}

#[tokio::test]
async fn a_get_needs_a_session_cookie_and_asks_the_daemon_for_its_route() {
    let changes = changes("get");
    // no daemon runs: a request without a cookie must not need one
    let (status, body) = answered(&changes, get("/api/changes/seen", false)).await;
    assert_eq!(
        (status, body.as_str()),
        (401, r#"{"error": "not signed in"}"#)
    );
    let asked = daemon(&changes.daemon_socket, OK);
    let (granted, said) = answered(&changes, get("/api/changes/seen", true)).await;
    assert_eq!((granted, said.as_str()), (200, r#"{"rev": "abc"}"#));
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""op":"rest""#) && line.contains(r#""route":{"route":"changes-seen"}"#),
        "{line}"
    );
    answered(&changes, get("/api/settings-layout", true)).await;
    assert!(
        asked
            .recv()
            .unwrap()
            .contains(r#""route":{"route":"settings-layout"}"#)
    );
}

#[tokio::test]
async fn a_post_follows_the_gates_of_do_post() {
    let changes = changes("post");
    let (open, said) = answered(&changes, post("/api/changes/seen", "{}")).await;
    assert_eq!(
        open, 503,
        "{said}: the gates are open, the daemon is not there"
    );
    let (mut foreign_parts, foreign_body) = post("/api/changes/seen", "{}").into_parts();
    foreign_parts
        .headers
        .insert(ORIGIN, "http://evil.example".parse().unwrap());
    let foreign = Request::from_parts(foreign_parts, foreign_body);
    let (refused, why) = answered(&changes, foreign).await;
    assert_eq!((refused, why.as_str()), (403, r#"{"error": "origin"}"#));
    let (mut bare_parts, bare_body) = post("/api/changes/seen", "{}").into_parts();
    bare_parts.headers.remove("cookie");
    let (signed_out, text) = answered(&changes, Request::from_parts(bare_parts, bare_body)).await;
    assert_eq!(
        (signed_out, text.as_str()),
        (401, r#"{"error": "not signed in"}"#)
    );
}

#[tokio::test]
async fn the_revision_goes_to_the_daemon_as_it_was_sent() {
    let changes = changes("rev");
    let asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":400,"body":{"error": "That revision is not allowed."}}"#,
    );
    let (status, body) = answered(&changes, post("/api/changes/seen", r#"{"rev": 5}"#)).await;
    assert_eq!(
        (status, body.as_str()),
        (400, r#"{"error": "That revision is not allowed."}"#)
    );
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""route":"changes-seen-set""#) && line.contains(r#""rev":5"#),
        "{line}"
    );
    answered(&changes, post("/api/changes/seen", "{}")).await;
    assert!(
        asked.recv().unwrap().contains(r#""rev":null"#),
        "no rev is null"
    );
}

#[tokio::test]
async fn a_body_that_is_no_object_still_gets_the_gate_first() {
    let changes = changes("body");
    let _asked = daemon(
        &changes.daemon_socket,
        r#"{"status":401,"body":{"error":"not signed in"}}"#,
    );
    let (status, _) = answered(&changes, post("/api/changes/seen", "[1]")).await;
    assert_eq!(status, 401);
}

async fn with_headers(
    changes: &Changes,
    request: Request<Full<Bytes>>,
) -> (u16, hyper::HeaderMap, String) {
    let client = Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    };
    let verb = verb(&request).unwrap();
    let response = serve(
        verb,
        request,
        &client,
        &Rest {
            daemon_socket: changes.daemon_socket.clone(),
        },
        Journal::new(Level::Error),
        1,
    )
    .await;
    let (head, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        head.status.as_u16(),
        head.headers,
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

#[tokio::test]
async fn an_unlock_hands_the_passphrase_to_the_daemon_and_only_a_string_that_fits() {
    let changes = changes("unlock");
    let asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":200,"body":{"status": "ok", "reason": "Unlocked."}}"#,
    );
    let (status, _, body) = with_headers(
        &changes,
        post("/api/unlock", r#"{"passphrase": "open sesame"}"#),
    )
    .await;
    assert_eq!(
        (status, body.as_str()),
        (200, r#"{"status": "ok", "reason": "Unlocked."}"#)
    );
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""route":"unlock""#) && line.contains(r#""passphrase":"open sesame""#),
        "{line}"
    );
    for not_a_passphrase in [r#"{"passphrase": 5}"#, "{}", r#"{"passphrase": null}"#] {
        with_headers(&changes, post("/api/unlock", not_a_passphrase)).await;
        assert!(
            asked.recv().unwrap().contains(r#""passphrase":null"#),
            "{not_a_passphrase}"
        );
    }
}

#[tokio::test]
async fn a_429_of_the_unlock_says_how_long_to_wait_in_the_header_too() {
    let changes = changes("unlock429");
    let _asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":429,"body":{"status": "failed", "reason": "Too many tries. Wait 30 seconds.", "retry_after": 30}}"#,
    );
    let (status, headers, body) =
        with_headers(&changes, post("/api/unlock", r#"{"passphrase": "x"}"#)).await;
    assert_eq!(status, 429);
    assert_eq!(headers["retry-after"], "30");
    assert!(body.contains(r#""retry_after": 30"#), "{body}");
}

#[tokio::test]
async fn an_unlock_follows_the_gates_of_do_post() {
    let changes = changes("unlock-gates");
    let (mut foreign, foreign_body) = post("/api/unlock", r#"{"passphrase": "x"}"#).into_parts();
    foreign
        .headers
        .insert(ORIGIN, "http://evil.example".parse().unwrap());
    let (status, _, body) =
        with_headers(&changes, Request::from_parts(foreign, foreign_body)).await;
    assert_eq!((status, body.as_str()), (403, r#"{"error": "origin"}"#));
    let (mut bare, bare_body) = post("/api/unlock", r#"{"passphrase": "x"}"#).into_parts();
    bare.headers.remove("cookie");
    let (code, _, text) = with_headers(&changes, Request::from_parts(bare, bare_body)).await;
    assert_eq!(
        (code, text.as_str()),
        (401, r#"{"error": "not signed in"}"#)
    );
}

/// A post to the pairing door: no cookie, no origin, as another server sends it.
fn pairing(path: &str, body: Vec<u8>) -> Request<Full<Bytes>> {
    Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(HOST, "homebox:8480")
        .header(CONTENT_TYPE, "application/json")
        .header(CONTENT_LENGTH, body.len())
        .body(Full::new(Bytes::from(body)))
        .unwrap()
}

#[tokio::test]
async fn the_pairing_door_takes_no_session_and_hands_the_body_over_as_it_came() {
    let changes = changes("pair");
    let asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":200,"body":{"v": 1, "ok": true}}"#,
    );
    let body = br#"{"v":1,"code":"x"}"#.to_vec();
    let (status, _, text) = with_headers(&changes, pairing("/api/remote/claim", body)).await;
    assert_eq!((status, text.as_str()), (200, r#"{"v": 1, "ok": true}"#));
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""op":"pair""#) && line.contains(r#""accept":false"#),
        "{line}"
    );
    assert!(line.contains(r#""client":"192.168.1.5""#), "{line}");
    assert!(
        line.contains(r#""body":"{\"v\":1,\"code\":\"x\"}""#),
        "{line}"
    );
    with_headers(&changes, pairing("/api/remote/push", b"{}".to_vec())).await;
    assert!(asked.recv().unwrap().contains(r#""accept":true"#));
}

#[tokio::test]
async fn a_body_that_is_too_long_or_no_text_goes_on_as_none() {
    let changes = changes("pair-none");
    let asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":404,"body":{"v": 1, "error": "code.unknown"}}"#,
    );
    let (status, _, text) =
        with_headers(&changes, pairing("/api/remote/claim", vec![b'x'; 4097])).await;
    assert_eq!(
        (status, text.as_str()),
        (404, r#"{"v": 1, "error": "code.unknown"}"#)
    );
    assert!(asked.recv().unwrap().contains(r#""body":null"#), "too long");
    with_headers(&changes, pairing("/api/remote/claim", vec![0xff, 0xfe])).await;
    assert!(
        asked.recv().unwrap().contains(r#""body":null"#),
        "not UTF-8"
    );
}

#[tokio::test]
async fn the_board_goes_to_the_daemon_with_or_without_a_session() {
    let changes = changes("board");
    let asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":200,"body":{"schema": 1, "tiles": []}}"#,
    );
    let (status, _, body) = with_headers(&changes, get("/api/board", false)).await;
    assert_eq!(
        (status, body.as_str()),
        (200, r#"{"schema": 1, "tiles": []}"#)
    );
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""op":"board""#) && line.contains(r#""credential":null"#),
        "{line}"
    );
    with_headers(&changes, get("/api/board", true)).await;
    let second = asked.recv().unwrap();
    assert!(
        second.contains(r#""kind":"cookie""#) && second.contains(r#""token":"tok""#),
        "{second}"
    );
}

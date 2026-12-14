use super::*;
use hobnix_core::log::Level;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::header::{CONTENT_LENGTH, CONTENT_TYPE, HOST, ORIGIN};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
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
    let socket = std::env::temp_dir().join(format!("hobnix-live-{name}-{}", std::process::id()));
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
        changes,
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

const OK: &str = r#"{"result":"answer","code":200,"body":{"ok": true}}"#;

#[test]
fn the_verbs_of_the_group() {
    let post_to = |path: &str| {
        verb(
            &Request::builder()
                .method(Method::POST)
                .uri(path)
                .body(())
                .unwrap(),
        )
    };
    assert_eq!(post_to("/api/live/refresh"), Some(Verb::Refresh));
    assert_eq!(post_to("/api/live/sample"), Some(Verb::Sample));
    assert_eq!(post_to("/api/events/subscribe"), Some(Verb::Subscribe));
    assert_eq!(post_to("/api/events"), None);
    assert_eq!(post_to("/api/plan"), None);
    let get = Request::builder()
        .uri("/api/live/refresh")
        .body(())
        .unwrap();
    assert_eq!(verb(&get), None);
}

#[tokio::test]
async fn a_refresh_names_its_topic_only_when_it_is_a_string() {
    let changes = changes("refresh");
    let asked = daemon(&changes.daemon_socket, OK);
    assert_eq!(
        answered(&changes, post("/api/live/refresh", r#"{"topic": "disks"}"#)).await,
        (200, r#"{"ok": true}"#.to_string())
    );
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""op":"live-refresh""#) && line.contains(r#""topic":"disks""#),
        "{line}"
    );
    answered(&changes, post("/api/live/refresh", r#"{"topic": 5}"#)).await;
    assert!(asked.recv().unwrap().contains(r#""topic":null"#));
}

#[tokio::test]
async fn a_sample_is_one_in_a_list_or_a_batch() {
    let changes = changes("sample");
    let asked = daemon(&changes.daemon_socket, OK);
    answered(
        &changes,
        post("/api/live/sample", r#"{"topic": "disks", "ms": 5}"#),
    )
    .await;
    assert!(
        asked
            .recv()
            .unwrap()
            .contains(r#""samples":[{"topic":"disks","ms":5}]"#)
    );
    answered(
        &changes,
        post(
            "/api/live/sample",
            r#"{"samples": [{"topic": "a", "ms": 1}]}"#,
        ),
    )
    .await;
    assert!(
        asked
            .recv()
            .unwrap()
            .contains(r#""samples":[{"topic":"a","ms":1}]"#)
    );
}

#[tokio::test]
async fn a_subscribe_hands_sid_and_topics_on_as_sent() {
    let changes = changes("subscribe");
    let asked = daemon(&changes.daemon_socket, OK);
    answered(
        &changes,
        post(
            "/api/events/subscribe",
            r#"{"sid": "page-0001", "topics": ["a", "b"]}"#,
        ),
    )
    .await;
    let line = asked.recv().unwrap();
    assert!(line.contains(r#""op":"events-subscribe""#), "{line}");
    assert!(
        line.contains(r#""sid":"page-0001""#) && line.contains(r#""topics":["a","b"]"#),
        "{line}"
    );
    answered(&changes, post("/api/events/subscribe", "{}")).await;
    let empty = asked.recv().unwrap();
    assert!(
        empty.contains(r#""sid":null"#) && empty.contains(r#""topics":null"#),
        "{empty}"
    );
}

#[tokio::test]
async fn the_origin_the_cookie_and_the_gate_come_first() {
    let changes = changes("first");
    let mut no_origin = post("/api/live/refresh", "{}");
    no_origin.headers_mut().remove(ORIGIN);
    assert_eq!(
        answered(&changes, no_origin).await,
        (403, r#"{"error": "origin"}"#.to_string())
    );
    let mut no_cookie = post("/api/live/refresh", "{}");
    no_cookie.headers_mut().remove("cookie");
    assert_eq!(
        answered(&changes, no_cookie).await,
        (401, r#"{"error": "not signed in"}"#.to_string())
    );
    let gate = self::changes("gate");
    let _asked = daemon(
        &gate.daemon_socket,
        r#"{"status":403,"body":{"error":"csrf"}}"#,
    );
    assert_eq!(
        answered(&gate, post("/api/live/sample", "[")).await,
        (403, r#"{"error": "csrf"}"#.to_string())
    );
}

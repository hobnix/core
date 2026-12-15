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
    let socket =
        std::env::temp_dir().join(format!("hobnix-terminal-{name}-{}", std::process::id()));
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
    let response = serve(request, &client, changes, Journal::new(Level::Error), 1).await;
    let (head, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        head.status.as_u16(),
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

const ISSUED: &str = r#"{"result":"issued","ticket":"abc"}"#;

fn without(header: &str, request: Request<Full<Bytes>>) -> Request<Full<Bytes>> {
    let (mut parts, incoming) = request.into_parts();
    parts.headers.remove(header);
    Request::from_parts(parts, incoming)
}

#[test]
fn the_route_of_the_ticket() {
    let with = |method: Method, path: &str| {
        is_ticket(
            &Request::builder()
                .method(method)
                .uri(path)
                .body(())
                .unwrap(),
        )
    };
    assert!(with(Method::POST, "/api/terminal"));
    assert!(!with(Method::GET, "/api/terminal"));
    assert!(!with(Method::POST, "/api/terminal/ws"));
    assert!(!with(Method::POST, "/api/vmconsole"));
    let bearer = Request::builder()
        .method(Method::POST)
        .uri("/api/terminal")
        .header("authorization", "Bearer abc")
        .body(())
        .unwrap();
    assert!(
        !is_ticket(&bearer),
        "a token never opens a shell: web-serve.py refuses it"
    );
}

#[tokio::test]
async fn a_ticket_is_the_answer_for_the_target_of_the_body() {
    let changes = changes("issued");
    let asked = daemon(&changes.daemon_socket, ISSUED);
    assert_eq!(
        answered(&changes, post("/api/terminal", r#"{"target": "web-ct"}"#)).await,
        (200, r#"{"ticket": "abc"}"#.to_string())
    );
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""op":"terminal-ticket""#) && line.contains(r#""target":"web-ct""#),
        "{line}"
    );
    answered(&changes, post("/api/terminal", r#"{"target": 5}"#)).await;
    assert!(
        asked.recv().unwrap().contains(r#""target":"""#),
        "not a string: no target"
    );
}

#[tokio::test]
async fn every_refusal_has_the_words_of_python() {
    for (value, status, text) in [
        (
            r#"{"result":"off"}"#,
            403,
            "Switch on the browser terminal under Settings > Users and access.",
        ),
        (
            r#"{"result":"bad-target"}"#,
            400,
            "That terminal is not allowed.",
        ),
        (
            r#"{"result":"locked"}"#,
            409,
            "The storage is locked: instances are down. Unlock it first.",
        ),
        (
            r#"{"result":"too-many"}"#,
            429,
            "Too many terminals are being opened. Try again in a moment.",
        ),
    ] {
        let changes = changes(&format!("refused{status}"));
        let _asked = daemon(&changes.daemon_socket, value);
        let (code, body) = answered(&changes, post("/api/terminal", r#"{"target": "host"}"#)).await;
        assert_eq!(code, status);
        assert_eq!(body, format!(r#"{{"error": "{text}"}}"#));
    }
}

#[tokio::test]
async fn a_missing_origin_and_no_cookie_are_answered_before_the_daemon_is_asked() {
    let changes = changes("gates");
    // no daemon runs: the answer must not need one
    let request = without("origin", post("/api/terminal", r#"{"target": "host"}"#));
    let (status, body) = answered(&changes, request).await;
    assert_eq!((status, body.as_str()), (403, r#"{"error": "origin"}"#));
    let no_cookie = without("cookie", post("/api/terminal", r#"{"target": "host"}"#));
    let (signed_out, said) = answered(&changes, no_cookie).await;
    assert_eq!(
        (signed_out, said.as_str()),
        (401, r#"{"error": "not signed in"}"#)
    );
}

#[tokio::test]
async fn a_foreign_origin_is_a_403() {
    let changes = changes("foreign");
    let (parts, incoming) = post("/api/terminal", r#"{"target": "host"}"#).into_parts();
    let mut parts = parts;
    parts
        .headers
        .insert(ORIGIN, "http://evil.example".parse().unwrap());
    let (status, _) = answered(&changes, Request::from_parts(parts, incoming)).await;
    assert_eq!(status, 403);
}

#[tokio::test]
async fn a_body_that_is_no_object_still_gets_the_gate_first() {
    let changes = changes("body");
    let _asked = daemon(
        &changes.daemon_socket,
        r#"{"status":401,"body":{"error":"not signed in"}}"#,
    );
    let (status, _) = answered(&changes, post("/api/terminal", "[1]")).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_daemon_that_is_away_is_a_503() {
    let changes = changes("away");
    let (status, _) = answered(&changes, post("/api/terminal", r#"{"target": "host"}"#)).await;
    assert_eq!(status, 503);
}

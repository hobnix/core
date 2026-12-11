use super::*;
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
    let socket = std::env::temp_dir().join(format!("hobnix-changes-{name}-{}", std::process::id()));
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
        .header("idempotency-key", "0123456789abcdef")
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

const PLAN: &str = r#"{"area": "shares", "args": ["a", "add"], "confirm": null}"#;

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
    assert_eq!(post_to("/api/plan"), Some(Verb::Plan));
    assert_eq!(post_to("/api/start?x=1"), Some(Verb::Start));
    assert_eq!(post_to("/api/unlock"), None);
    let get = Request::builder().uri("/api/plan").body(()).unwrap();
    assert_eq!(verb(&get), None);
    let bearer = Request::builder()
        .method(Method::POST)
        .uri("/api/plan")
        .header("authorization", "Bearer hn_1")
        .body(())
        .unwrap();
    assert_eq!(verb(&bearer), None);
}

#[tokio::test]
async fn a_start_goes_to_the_daemon_with_its_request_id() {
    let changes = changes("start");
    let asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":200,"body":{"ok": true}}"#,
    );
    let body = r#"{"area": "shares", "args": ["a", "add"], "selection": ["x", "y"]}"#;
    assert_eq!(
        answered(&changes, post("/api/start", body)).await,
        (200, r#"{"ok": true}"#.to_string())
    );
    let line = asked.recv().unwrap();
    for part in [
        r#""op":"start""#,
        r#""area":"shares""#,
        r#""selection":["x","y"]"#,
        r#""request_id":"0123456789abcdef""#,
        r#""csrf":"c""#,
    ] {
        assert!(line.contains(part), "{part} in {line}");
    }
}

#[tokio::test]
async fn a_plan_ignores_the_request_id() {
    let changes = changes("plan");
    let asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":200,"body":{"rows": []}}"#,
    );
    let _answer = answered(&changes, post("/api/plan", PLAN)).await;
    let line = asked.recv().unwrap();
    assert!(line.contains(r#""op":"plan""#), "{line}");
    assert!(!line.contains("request_id"), "{line}");
}

#[tokio::test]
async fn a_refusal_of_the_daemon_is_written_as_python_writes_it() {
    let changes = changes("refused");
    let _asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"refused","refusal":{"outcome":"refused","status":403,"error":"csrf"}}"#,
    );
    assert_eq!(
        answered(&changes, post("/api/plan", PLAN)).await,
        (403, r#"{"error": "csrf"}"#.to_string())
    );
}

#[tokio::test]
async fn what_the_browser_got_wrong_is_answered_after_the_gate() {
    let open = changes("gate-open");
    let asked = daemon(
        &open.daemon_socket,
        r#"{"status":404,"body":{"error":"no such session"}}"#,
    );
    let wrong = [
        ("need a JSON body", "["),
        ("That change is not allowed.", r#"{"area": 5, "args": []}"#),
        (
            "That change is not allowed.",
            r#"{"area": "a", "args": [1]}"#,
        ),
        (
            "That change is not allowed.",
            r#"{"area": "a", "args": [], "stdin": 5}"#,
        ),
        (
            "That change is not allowed.",
            r#"{"area": "a", "args": [], "selection": "x"}"#,
        ),
    ];
    for (error, body) in wrong {
        let (status, text) = answered(&open, post("/api/plan", body)).await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(text, format!(r#"{{"error": "{error}"}}"#), "{body}");
        assert!(asked.recv().unwrap().contains(r#""op":"sessions-end""#));
    }
    let closed = changes("gate-closed");
    let _asked = daemon(
        &closed.daemon_socket,
        r#"{"status":401,"body":{"error":"not signed in"}}"#,
    );
    assert_eq!(
        answered(&closed, post("/api/plan", "[")).await,
        (401, r#"{"error": "not signed in"}"#.to_string())
    );
}

#[tokio::test]
async fn the_origin_and_the_cookie_come_first() {
    let changes = changes("first");
    let mut no_origin = post("/api/plan", PLAN);
    no_origin.headers_mut().remove(ORIGIN);
    assert_eq!(
        answered(&changes, no_origin).await,
        (403, r#"{"error": "origin"}"#.to_string())
    );
    let mut no_cookie = post("/api/plan", PLAN);
    no_cookie.headers_mut().remove("cookie");
    assert_eq!(
        answered(&changes, no_cookie).await,
        (401, r#"{"error": "not signed in"}"#.to_string())
    );
}

#[tokio::test]
async fn a_selection_of_four_mib_gets_through_the_body_limit() {
    let changes = changes("big");
    let asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":200,"body":{"ok": true}}"#,
    );
    let names: Vec<String> = (0..4000).map(|n| format!("{n:0>1000}")).collect();
    let body = json!({"area": "shares", "args": ["a", "add"], "selection": names}).to_string();
    assert!(body.len() > (3 << 20));
    assert_eq!(answered(&changes, post("/api/start", &body)).await.0, 200);
    assert!(asked.recv().unwrap().len() > (3 << 20));
}

#[tokio::test]
async fn a_daemon_that_is_away_is_a_503() {
    let away = changes("away");
    let (status, text) = answered(&away, post("/api/plan", PLAN)).await;
    assert_eq!(status, 503);
    assert!(text.starts_with(r#"{"code": "daemon.away""#), "{text}");
}

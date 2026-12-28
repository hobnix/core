use super::*;
use hobnix_core::api::socket::{MAX_LINE, MAX_REQUEST_LINE};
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
async fn the_largest_body_fits_in_one_request_line() {
    let changes = changes("big");
    let asked = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":200,"body":{"ok": true}}"#,
    );
    // Names of 255 characters, the longest web-serve.py takes, then spaces up to the body limit both web services have.
    let name = "n".repeat(255);
    let names = vec![name.as_str(); (MAX_BODY - 100) / (name.len() + 3)];
    let body = json!({"area": "shares", "args": ["a", "add"], "selection": names}).to_string();
    let spaces = " ".repeat(MAX_BODY - body.len());
    let body = body + &spaces;
    assert_eq!(body.len(), MAX_BODY);
    assert_eq!(answered(&changes, post("/api/start", &body)).await.0, 200);
    let line = asked.recv().unwrap();
    assert!(line.len() > MAX_LINE, "{}", line.len());
    assert!(line.trim_end().len() <= MAX_REQUEST_LINE, "{}", line.len());
    let request: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(request.to_string().matches(&name).count(), names.len());
}

#[tokio::test]
async fn a_daemon_that_is_away_is_a_503() {
    let away = changes("away");
    let (status, text) = answered(&away, post("/api/plan", PLAN)).await;
    assert_eq!(status, 503);
    assert!(text.starts_with(r#"{"code": "daemon.away""#), "{text}");
}

/// ADR 0039 rules 5 and 7: an unknown field is refused after the gate, and a daemon answer names the level.
#[tokio::test]
async fn an_unknown_field_is_refused_and_an_answer_names_the_level() {
    let refused = changes("unknown");
    let _asked = daemon(
        &refused.daemon_socket,
        r#"{"status":404,"body":{"error": "no such session"}}"#,
    );
    let body = r#"{"area": "shares", "args": [], "extra": 1}"#;
    let (status, text) = answered(&refused, post("/api/plan", body)).await;
    assert_eq!(status, 400);
    assert!(text.contains(r#""code": "api.unknown-field""#), "{text}");

    let answering = changes("level");
    let _level_asked = daemon(
        &answering.daemon_socket,
        r#"{"result":"answer","code":200,"body":{}}"#,
    );
    let client = Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    };
    let journal = Journal::new(Level::Error);
    let response = serve(
        Verb::Plan,
        post("/api/plan", PLAN),
        &client,
        &answering,
        journal,
        1,
    )
    .await;
    assert_eq!(
        response.headers()["x-hs-api-level"],
        hobnix_core::api::API_LEVEL.to_string()
    );
}

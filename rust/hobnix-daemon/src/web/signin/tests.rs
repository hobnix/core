use super::*;
use http_body_util::{BodyExt, Full};
use hyper::header::{CONTENT_LENGTH, CONTENT_TYPE, HOST, ORIGIN};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};

/// A daemon on `socket` that answers every session operation with `value` and tells what it was asked.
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

fn signin(name: &str) -> Signin {
    let socket = std::env::temp_dir().join(format!("hobnix-signin-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_file(&socket);
    Signin {
        daemon_socket: socket,
    }
}

fn request(method: Method, path: &str, body: &str) -> hyper::http::request::Builder {
    let _ = body;
    Request::builder()
        .method(method)
        .uri(path)
        .header(HOST, "homebox:8480")
}

fn json_post(path: &str, body: &str) -> Request<Full<Bytes>> {
    request(Method::POST, path, body)
        .header(ORIGIN, "http://homebox:8480")
        .header(CONTENT_TYPE, "application/json")
        .header(CONTENT_LENGTH, body.len())
        .header("user-agent", "Mozilla/5.0 Firefox/130.0")
        .header("cookie", "a=b; hs_session=old; c=d")
        .header("x-csrf-token", "tok")
        .body(Full::new(Bytes::from(body.to_owned())))
        .unwrap()
}

async fn served(signin: &Signin, request: Request<Full<Bytes>>) -> (StatusCode, HeaderMap, String) {
    let route = route(&request).unwrap();
    let client = Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    };
    let response = serve(
        route,
        request,
        &client,
        signin,
        Journal::new(Level::Error),
        1,
    )
    .await;
    let (head, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        head.status,
        head.headers,
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

const LOGIN: &str = r#"{"realm": "local", "user": "adminuser", "password": "secret"}"#;

#[test]
fn the_routes_of_the_group() {
    let plain = |method: Method, path: &str| route(&request(method, path, "").body(()).unwrap());
    assert_eq!(plain(Method::GET, "/api/session?x=1"), Some(Route::Session));
    assert_eq!(plain(Method::HEAD, "/api/sessions"), Some(Route::Sessions));
    assert_eq!(plain(Method::POST, "/api/login"), Some(Route::Login));
    assert_eq!(plain(Method::POST, "/api/setup"), Some(Route::Setup));
    assert_eq!(plain(Method::POST, "/api/logout"), Some(Route::Logout));
    assert_eq!(
        plain(Method::POST, "/api/sessions/end"),
        Some(Route::SessionsEnd)
    );
    assert_eq!(
        plain(Method::POST, "/api/sessions/end-others"),
        Some(Route::SessionsEndOthers)
    );
    for (method, path) in [
        (Method::GET, "/api/login"),
        (Method::POST, "/api/session"),
        (Method::POST, "/api/plan"),
        (Method::GET, "/api/sessions/end"),
        (Method::GET, "//api/session"),
        (Method::GET, "http://homebox/api/session"),
    ] {
        assert_eq!(plain(method, path), None, "{path}");
    }
    let bearer = request(Method::GET, "/api/session", "")
        .header("authorization", "Bearer hn_1")
        .body(())
        .unwrap();
    assert_eq!(route(&bearer), None);
}

#[tokio::test]
async fn a_login_goes_to_the_daemon_and_its_answer_is_written_as_python_writes_it() {
    let signin = signin("login");
    let asked = daemon(
        &signin.daemon_socket,
        r#"{"status":200,"body":{"user":"adminuser","realm":"local","csrf":"c"},"cookie":{"value":"abc","max_age":60}}"#,
    );
    let (status, headers, body) = served(&signin, json_post("/api/login", LOGIN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        r#"{"user": "adminuser", "realm": "local", "csrf": "c"}"#
    );
    assert_eq!(
        headers[header::SET_COOKIE],
        "hs_session=abc; Path=/; HttpOnly; SameSite=Strict; Max-Age=60"
    );
    assert_eq!(headers[CONTENT_TYPE], "application/json");
    let line = asked.recv().unwrap();
    for part in [
        r#""op":"login""#,
        r#""client":"192.168.1.5""#,
        r#""ua":"Firefox""#,
        r#""cookie":"old""#,
    ] {
        assert!(line.contains(part), "{part} in {line}");
    }
}

#[tokio::test]
async fn a_refusal_of_the_daemon_keeps_its_retry_time() {
    let signin = signin("retry");
    let _asked = daemon(
        &signin.daemon_socket,
        r#"{"status":429,"body":{"error":"Too many tries. Wait 7 seconds.","retry_after":7},"retry_after":7}"#,
    );
    let (status, headers, _body) = served(&signin, json_post("/api/login", LOGIN)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers[header::RETRY_AFTER], "7");
}

/// The status and the body of the answer.
async fn answered(signin: &Signin, request: Request<Full<Bytes>>) -> (StatusCode, String) {
    let (status, _headers, body) = served(signin, request).await;
    (status, body)
}

fn said(status: StatusCode, body: &str) -> (StatusCode, String) {
    (status, body.to_owned())
}

#[tokio::test]
async fn what_the_browser_got_wrong_is_answered_without_the_daemon() {
    let signin = signin("wrong");
    let no_origin = request(Method::POST, "/api/login", LOGIN)
        .header(CONTENT_TYPE, "application/json")
        .header(CONTENT_LENGTH, LOGIN.len())
        .body(Full::new(Bytes::from(LOGIN)))
        .unwrap();
    assert_eq!(
        answered(&signin, no_origin).await,
        said(StatusCode::FORBIDDEN, r#"{"error": "origin"}"#)
    );
    for (kind, text) in [
        ("text/plain", LOGIN),
        ("application/json", "[1]"),
        ("application/json", "{"),
    ] {
        let mut post = json_post("/api/login", text);
        post.headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static(kind));
        assert_eq!(
            answered(&signin, post).await,
            said(StatusCode::BAD_REQUEST, r#"{"error": "need a JSON body"}"#),
            "{text}"
        );
    }
    let long = format!(
        r#"{{"realm": "local", "user": "a", "password": "{}"}}"#,
        "x".repeat(257)
    );
    for text in [
        r#"{"realm": "local", "user": 1, "password": "x"}"#,
        r#"{"user": "a"}"#,
        long.as_str(),
    ] {
        assert_eq!(
            answered(&signin, json_post("/api/login", text)).await,
            said(
                StatusCode::BAD_REQUEST,
                r#"{"error": "Enter a user name and a password."}"#
            ),
            "{text}"
        );
    }
    assert_eq!(
        answered(&signin, json_post("/api/setup", r#"{"token": "t"}"#)).await,
        said(
            StatusCode::BAD_REQUEST,
            r#"{"error": "Enter the code from the console and a new password."}"#
        )
    );
}

#[tokio::test]
async fn a_body_over_the_limit_ends_the_connection() {
    let signin = signin("long");
    let mut post = json_post("/api/login", "{}");
    post.headers_mut()
        .insert(CONTENT_LENGTH, HeaderValue::from_static("4097"));
    let (status, headers, body) = served(&signin, post).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, r#"{"error": "need a JSON body"}"#);
    assert_eq!(headers[CONNECTION], "close");
}

#[tokio::test]
async fn without_a_cookie_nobody_is_signed_in() {
    let signin = signin("nocookie");
    let not_signed_in = said(StatusCode::UNAUTHORIZED, r#"{"error": "not signed in"}"#);
    for path in ["/api/session", "/api/sessions"] {
        let get = request(Method::GET, path, "")
            .body(Full::new(Bytes::new()))
            .unwrap();
        assert_eq!(answered(&signin, get).await, not_signed_in, "{path}");
    }
    let mut end = json_post("/api/sessions/end", r#"{"id": "0123456789abcdef"}"#);
    end.headers_mut().remove("cookie");
    assert_eq!(answered(&signin, end).await, not_signed_in);
}

#[tokio::test]
async fn the_gate_answers_before_a_body_that_is_no_json() {
    let closed = signin("gate");
    let _asked = daemon(
        &closed.daemon_socket,
        r#"{"status":403,"body":{"error":"csrf"}}"#,
    );
    assert_eq!(
        answered(&closed, json_post("/api/sessions/end-others", "[")).await,
        said(StatusCode::FORBIDDEN, r#"{"error": "csrf"}"#)
    );
    let open = signin("gate-open");
    let asked = daemon(
        &open.daemon_socket,
        r#"{"status":404,"body":{"error":"no such session"}}"#,
    );
    assert_eq!(
        answered(&open, json_post("/api/sessions/end-others", "[")).await,
        said(StatusCode::BAD_REQUEST, r#"{"error": "need a JSON body"}"#)
    );
    assert!(asked.recv().unwrap().contains(r#""op":"sessions-end""#));
}

#[tokio::test]
async fn an_end_names_the_session_in_the_body_only_when_it_is_a_string() {
    let signin = signin("end");
    let asked = daemon(
        &signin.daemon_socket,
        r#"{"status":200,"body":{"ok": true, "ended": 1}}"#,
    );
    let named = json_post("/api/sessions/end", r#"{"id": "0123456789abcdef"}"#);
    assert_eq!(
        answered(&signin, named).await,
        said(StatusCode::OK, r#"{"ok": true, "ended": 1}"#)
    );
    let line = asked.recv().unwrap();
    assert!(line.contains(r#""id":"0123456789abcdef""#), "{line}");
    assert!(line.contains(r#""csrf":"tok""#), "{line}");
    let _answer = answered(&signin, json_post("/api/sessions/end", r#"{"id": 5}"#)).await;
    assert!(!asked.recv().unwrap().contains(r#""id":""#));
}

#[tokio::test]
async fn a_daemon_that_is_away_is_a_503_with_its_code() {
    let signin = signin("away");
    let (status, body) = answered(&signin, json_post("/api/login", LOGIN)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        body.starts_with(r#"{"code": "daemon.away", "error": ""#),
        "{body}"
    );
}

#[tokio::test]
async fn a_request_that_stays_with_python_moves_the_session_on() {
    let signin = signin("touch");
    let asked = daemon(
        &signin.daemon_socket,
        r#"{"status":200,"body":{"ok": true}}"#,
    );
    let plan = request(Method::POST, "/api/plan", "")
        .header("cookie", "hs_session=abc")
        .body(())
        .unwrap();
    touch(&signin, &plan, Journal::new(Level::Error));
    let line = tokio::task::spawn_blocking(move || asked.recv().unwrap())
        .await
        .unwrap();
    assert!(
        line.contains(r#""op":"touch""#) && line.contains(r#""cookie":"abc""#),
        "{line}"
    );
    for (path, cookie, bearer) in [
        ("/assets/a.js", "hs_session=abc", ""),
        ("/api/plan", "other=1", ""),
        ("/api/plan", "hs_session=abc", "Bearer hn_1"),
    ] {
        let quiet = request(Method::GET, path, "")
            .header("cookie", cookie)
            .header("authorization", bearer)
            .body(())
            .unwrap();
        touch(&signin, &quiet, Journal::new(Level::Error));
    }
}

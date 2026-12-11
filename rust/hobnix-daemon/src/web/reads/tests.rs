use super::*;
use http_body_util::BodyExt;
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

fn reads(name: &str) -> Reads {
    let socket = std::env::temp_dir().join(format!("hobnix-reads-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_file(&socket);
    Reads {
        daemon_socket: socket,
    }
}

fn get(path: &str, cookie: Option<&str>) -> Request<()> {
    let mut request = Request::builder().uri(path).header("host", "homebox:8480");
    if let Some(cookie) = cookie {
        request = request.header("cookie", cookie);
    }
    request.body(()).unwrap()
}

async fn served(reads: &Reads, request: &Request<()>) -> (StatusCode, hyper::HeaderMap, String) {
    let client = Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    };
    let response = serve(request, &client, reads, Journal::new(Level::Error), 1).await;
    let (head, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        head.status,
        head.headers,
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

#[test]
fn the_reads_of_the_group() {
    for path in ["/api/sys/status", "/api/sys/disk/list?x=1", "/api/sys/"] {
        assert!(is_read(&get(path, None)), "{path}");
    }
    for path in [
        "/api/sys/jobs/stream/hs-job-1",
        "/api/session",
        "/api/system",
        "//api/sys/x",
        "http://homebox/api/sys/x",
    ] {
        assert!(!is_read(&get(path, None)), "{path}");
    }
    let bearer = Request::builder()
        .uri("/api/sys/status")
        .header("authorization", "Bearer hn_1")
        .body(())
        .unwrap();
    assert!(!is_read(&bearer));
    let post = Request::builder()
        .method(Method::POST)
        .uri("/api/sys/status")
        .body(())
        .unwrap();
    assert!(!is_read(&post));
}

#[tokio::test]
async fn a_read_without_a_cookie_is_not_signed_in() {
    let reads = reads("nocookie");
    let (status, _headers, body) = served(&reads, &get("/api/sys/status", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, r#"{"error": "not signed in"}"#);
}

#[tokio::test]
async fn the_daemon_gets_the_words_the_query_and_the_flag() {
    let reads = reads("asked");
    let asked = daemon(
        &reads.daemon_socket,
        r#"{"result":"answer","code":200,"body":{"rows": [["a", "é"]]},"age":4,"updated":"2026-12-11T00:00:00Z","status":"expired","headers":[["Retry-After","3"]]}"#,
    );
    let request = get(
        "/api/sys/disk//list%20x/?name=a+b&empty=&fresh=1&n=2",
        Some("a=b; hs_session=tok"),
    );
    let (status, headers, body) = served(&reads, &request).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        r#"{"rows": [["a", "@u00e9"]]}"#.replace("@u", "\u{5c}u")
    );
    assert_eq!(headers["x-hs-age"], "4");
    assert_eq!(headers["x-hs-updated"], "2026-12-11T00:00:00Z");
    assert_eq!(headers["x-hs-status"], "expired");
    assert_eq!(headers["retry-after"], "3");
    let line = asked.recv().unwrap();
    for part in [
        r#""op":"read""#,
        r#""words":["disk","list x"]"#,
        r#""query":[["name","a b"],["n","2"]]"#,
        r#""fresh":true"#,
        r#""client":"192.168.1.5""#,
        r#""token":"tok""#,
    ] {
        assert!(line.contains(part), "{part} in {line}");
    }
}

/// The status and the body of the answer.
async fn answered(reads: &Reads, request: &Request<()>) -> (StatusCode, String) {
    let (status, _headers, body) = served(reads, request).await;
    (status, body)
}

#[tokio::test]
async fn a_role_refusal_names_both_roles() {
    let role = reads("role");
    let _asked = daemon(
        &role.daemon_socket,
        r#"{"result":"refused","refusal":{"outcome":"refused","status":403,"error":"Your role (viewer) may not do this. It needs admin.","required":"admin","role":"viewer"}}"#,
    );
    assert_eq!(
        answered(&role, &get("/api/sys/x", Some("hs_session=t"))).await,
        (
            StatusCode::FORBIDDEN,
            r#"{"error": "Your role (viewer) may not do this. It needs admin.", "required": "admin", "role": "viewer"}"#.to_string()
        )
    );
}

#[tokio::test]
async fn a_throttled_address_gets_its_retry_time_in_the_body_and_the_header() {
    let wait = reads("wait");
    let _asked = daemon(
        &wait.daemon_socket,
        r#"{"result":"refused","refusal":{"outcome":"refused","status":429,"error":"Too many tries. Wait 7 seconds.","retry_after":7}}"#,
    );
    let (status, headers, body) = served(&wait, &get("/api/sys/x", Some("hs_session=t"))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers["retry-after"], "7");
    assert_eq!(
        body,
        r#"{"error": "Too many tries. Wait 7 seconds.", "retry_after": 7}"#
    );
}

#[tokio::test]
async fn a_refused_token_has_no_retry_time_in_the_body() {
    let bearer = reads("bearer");
    let _asked = daemon(
        &bearer.daemon_socket,
        r#"{"result":"refused","refusal":{"outcome":"refused","status":429,"error":"Locked.","retry_after":300,"bearer":true}}"#,
    );
    let (status, headers, body) = served(&bearer, &get("/api/sys/x", Some("hs_session=t"))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers["www-authenticate"], "Bearer");
    assert_eq!(headers["retry-after"], "300");
    assert_eq!(body, r#"{"error": "Locked."}"#);
}

#[tokio::test]
async fn an_unknown_read_is_404() {
    let known = reads("unknown");
    let _asked = daemon(&known.daemon_socket, r#"{"result":"unknown"}"#);
    assert_eq!(
        answered(&known, &get("/api/sys/x", Some("hs_session=t"))).await,
        (StatusCode::NOT_FOUND, r#"{"error": "unknown"}"#.to_string())
    );
}

#[tokio::test]
async fn a_daemon_that_is_away_is_a_503_with_its_code() {
    let away = reads("away");
    let (status, body) = answered(&away, &get("/api/sys/x", Some("hs_session=t"))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body.starts_with(r#"{"code": "daemon.away""#), "{body}");
}

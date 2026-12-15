use super::*;
use http_body_util::BodyExt;
use hyper::header::{COOKIE, HOST};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;

/// A daemon on `socket` that answers one request with `lines` (one value each) and then closes; the request line it got is sent back.
fn daemon(socket: &Path, lines: &'static [&'static str]) -> std::sync::mpsc::Receiver<String> {
    let listener = UnixListener::bind(socket).unwrap();
    let (sent, asked) = std::sync::mpsc::channel();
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
    });
    asked
}

fn group(name: &str) -> Streams {
    let socket = std::env::temp_dir().join(format!("hobnix-follow-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_file(&socket);
    Streams {
        daemon_socket: socket,
    }
}

fn get(path: &str, cookie: Option<&str>, origin: Option<&str>) -> Request<()> {
    let mut request = Request::builder().uri(path).header(HOST, "homebox:8480");
    if let Some(cookie) = cookie {
        request = request.header(COOKIE, cookie);
    }
    if let Some(origin) = origin {
        request = request.header(ORIGIN, origin);
    }
    request.body(()).unwrap()
}

async fn served(streams: &Streams, request: &Request<()>) -> (u16, hyper::HeaderMap, String) {
    let client = Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    };
    let route = route(request).expect("a route of this group");
    let response = serve(
        route,
        request,
        &client,
        streams,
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

#[test]
fn the_routes_of_the_group() {
    let found = |path: &str| route(&get(path, None, None));
    assert_eq!(
        found("/api/sys/jobs/stream/hs-job%40x?from=3"),
        Some(Route::Job("hs-job@x".to_owned()))
    );
    assert_eq!(
        found("/api/logs/stream/ct?name=a"),
        Some(Route::Log("ct".to_owned()))
    );
    assert_eq!(found("/api/netmap/stream"), Some(Route::Netmap));
    assert_eq!(found("/api/netmap/stream/x"), None);
    assert_eq!(found("/api/events"), None);
    let post = Request::builder()
        .method(Method::POST)
        .uri("/api/netmap/stream")
        .body(())
        .unwrap();
    assert_eq!(route(&post), None);
    let bearer = Request::builder()
        .uri("/api/netmap/stream")
        .header("authorization", "Bearer abc")
        .body(())
        .unwrap();
    assert_eq!(route(&bearer), None);
}

#[test]
fn every_line_is_the_bytes_that_python_writes() {
    let rows = JobLine::Rows {
        rows: vec![vec!["line".to_owned(), "caf\u{e9}".to_owned()]],
    };
    assert_eq!(
        sse_job(&rows),
        "data: {\"rows\": [[\"line\", \"caf\\u00e9\"]]}\n\n"
    );
    assert_eq!(
        sse_job(&JobLine::Beat),
        ": ping\n\nevent: beat\ndata: {}\n\n"
    );
    assert_eq!(sse_job(&JobLine::End), "event: end\ndata: {}\n\n");
    let lines = LogLine::Lines {
        lines: vec!["a".to_owned(), "b".to_owned()],
    };
    assert_eq!(sse_log(&lines), "data: {\"lines\": [\"a\", \"b\"]}\n\n");
    assert_eq!(sse_log(&LogLine::Ping), ": ping\n\n");
    assert_eq!(sse_log(&LogLine::End), "event: end\ndata: {}\n\n");
    let sample = NetmapLine::Sample {
        time: 5,
        rows: vec![vec!["a".to_owned(), "1".to_owned(), "-".to_owned()]],
    };
    assert_eq!(
        sse_netmap(&sample),
        "data: {\"t\": 5, \"rows\": [[\"a\", \"1\", \"-\"]]}\n\n"
    );
    assert_eq!(
        sse_netmap(&NetmapLine::Beat),
        ": ping\n\nevent: beat\ndata: {}\n\n"
    );
    assert_eq!(sse_netmap(&NetmapLine::End), "event: end\ndata: {}\n\n");
}

#[tokio::test]
async fn an_open_job_stream_is_its_retry_line_and_what_the_daemon_says() {
    let streams = group("job");
    let asked = daemon(
        &streams.daemon_socket,
        &[
            r#"{"result":"open"}"#,
            r#"{"event":"rows","rows":[["state","ok"]]}"#,
            r#"{"event":"end"}"#,
        ],
    );
    let request = get(
        "/api/sys/jobs/stream/hs-job%40x?from=7",
        Some("hs_session=tok"),
        None,
    );
    let (status, headers, body) = served(&streams, &request).await;
    assert_eq!(status, 200);
    assert_eq!(headers["content-type"], "text/event-stream");
    assert_eq!(
        body,
        "retry: 3000\n\ndata: {\"rows\": [[\"state\", \"ok\"]]}\n\nevent: end\ndata: {}\n\n"
    );
    let line = asked.recv().unwrap();
    assert!(line.contains(r#""op":"job-stream""#), "{line}");
    assert!(line.contains(r#""unit":"hs-job@x""#), "{line}");
    assert!(line.contains(r#""from":"7""#), "{line}");
}

#[tokio::test]
async fn a_log_stream_hands_over_the_query_and_checks_the_origin() {
    let streams = group("log");
    let asked = daemon(
        &streams.daemon_socket,
        &[r#"{"result":"open"}"#, r#"{"event":"end"}"#],
    );
    let request = get(
        "/api/logs/stream/ct?name=web&empty=",
        Some("hs_session=tok"),
        None,
    );
    let (status, _, body) = served(&streams, &request).await;
    assert_eq!(
        (status, body.as_str()),
        (200, "retry: 3000\n\nevent: end\ndata: {}\n\n")
    );
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""kind":"ct""#) && line.contains(r#""query":[["name","web"]]"#),
        "{line}"
    );
    let other = get(
        "/api/logs/stream/ct",
        Some("hs_session=tok"),
        Some("http://evil.example"),
    );
    assert_eq!(served(&streams, &other).await.0, 403);
}

#[tokio::test]
async fn a_netmap_stream_is_the_samples() {
    let streams = group("netmap");
    let _asked = daemon(
        &streams.daemon_socket,
        &[
            r#"{"result":"open"}"#,
            r#"{"event":"sample","t":9,"rows":[["a","1","2"]]}"#,
            r#"{"event":"beat"}"#,
        ],
    );
    let request = get("/api/netmap/stream", Some("hs_session=tok"), None);
    let (_, _, body) = served(&streams, &request).await;
    assert_eq!(
        body,
        "retry: 3000\n\ndata: {\"t\": 9, \"rows\": [[\"a\", \"1\", \"2\"]]}\n\n: ping\n\nevent: beat\ndata: {}\n\n"
    );
}

#[tokio::test]
async fn what_is_wrong_is_answered_before_a_stream_starts() {
    let streams = group("wrong");
    let no_cookie = get("/api/netmap/stream", None, None);
    assert_eq!(served(&streams, &no_cookie).await.0, 401);
    for (opened, path, status, error) in [
        (
            r#"{"result":"full"}"#,
            "/api/sys/jobs/stream/u",
            503,
            "too many open streams",
        ),
        (
            r#"{"result":"full"}"#,
            "/api/logs/stream/system",
            503,
            "too many open log streams",
        ),
        (
            r#"{"result":"unavailable"}"#,
            "/api/logs/stream/system",
            503,
            "could not start",
        ),
        (
            r#"{"result":"unknown"}"#,
            "/api/logs/stream/nope",
            404,
            "unknown",
        ),
    ] {
        let each = group("wrong2");
        let _sent = daemon(&each.daemon_socket, Box::leak(Box::new([opened])));
        let (code, _, body) = served(&each, &get(path, Some("hs_session=tok"), None)).await;
        assert_eq!(code, status, "{path}");
        assert!(body.contains(error), "{body}");
    }
}

use super::*;
use http_body_util::BodyExt;
use hyper::header::{COOKIE, HOST};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;

/// A daemon on `socket` that answers an `events` request with `lines` (one line each) and then closes.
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

fn events(name: &str) -> Events {
    let socket = std::env::temp_dir().join(format!("hobnix-sse-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_file(&socket);
    Events {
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

async fn served(events: &Events, request: &Request<()>) -> (u16, hyper::HeaderMap, String) {
    let client = Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    };
    let response = serve(request, &client, events, Journal::new(Level::Error), 1).await;
    let (head, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        head.status.as_u16(),
        head.headers,
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

#[test]
fn the_route_of_the_stream() {
    assert!(is_stream(&get("/api/events?topics=a", None, None)));
    for path in ["/api/events/subscribe", "/api/event", "//api/events"] {
        assert!(!is_stream(&get(path, None, None)), "{path}");
    }
    let bearer = Request::builder()
        .uri("/api/events")
        .header("authorization", "Bearer hn_1")
        .body(())
        .unwrap();
    assert!(!is_stream(&bearer));
}

#[test]
fn every_line_is_the_bytes_that_events_of_python_writes() {
    let changed = StreamLine::Changed {
        topic: "disks".to_owned(),
        generation: 4,
    };
    assert_eq!(
        sse(&changed),
        "event: changed\ndata: {\"topic\": \"disks\", \"gen\": 4}\n\n"
    );
    let row = json!({"id": 12, "kind": "disk.x", "payload": null});
    assert_eq!(
        sse(&StreamLine::Domain { row }),
        "id: 12\nevent: domain\ndata: {\"id\": 12, \"kind\": \"disk.x\", \"payload\": null}\n\n"
    );
    assert_eq!(sse(&StreamLine::Resync), "event: resync\ndata: {}\n\n");
    assert_eq!(sse(&StreamLine::Down), "event: down\ndata: {}\n\n");
    assert_eq!(sse(&StreamLine::Up), "event: up\ndata: {}\n\n");
    assert_eq!(
        sse(&StreamLine::Beat),
        ": ping\n\nevent: beat\ndata: {}\n\n"
    );
}

#[tokio::test]
async fn an_open_stream_is_its_retry_line_and_what_the_daemon_says() {
    let events = events("open");
    let asked = daemon(
        &events.daemon_socket,
        &[
            r#"{"result":"open"}"#,
            r#"{"event":"down"}"#,
            r#"{"event":"changed","topic":"disks","generation":3}"#,
        ],
    );
    let request = get(
        "/api/events?topics=disks&sid=page-0001",
        Some("a=b; hs_session=tok"),
        Some("http://homebox:8480"),
    );
    let (status, headers, body) = served(&events, &request).await;
    assert_eq!(status, 200);
    assert_eq!(headers["content-type"], "text/event-stream");
    assert_eq!(headers["connection"], "close");
    assert_eq!(headers["x-accel-buffering"], "no");
    assert_eq!(
        headers.get_all("cache-control").iter().collect::<Vec<_>>(),
        ["no-store", "no-cache"]
    );
    assert_eq!(
        body,
        "retry: 3000\n\nevent: down\ndata: {}\n\nevent: changed\ndata: {\"topic\": \"disks\", \"gen\": 3}\n\n"
    );
    let line = asked.recv().unwrap();
    for part in [
        r#""op":"events""#,
        r#""topics":"disks""#,
        r#""sid":"page-0001""#,
        r#""token":"tok""#,
    ] {
        assert!(line.contains(part), "{part} in {line}");
    }
}

#[tokio::test]
async fn an_absent_topics_parameter_is_every_topic_and_an_empty_one_is_none() {
    let all = events("all");
    let asked = daemon(&all.daemon_socket, &[r#"{"result":"open"}"#]);
    served(&all, &get("/api/events", Some("hs_session=t"), None)).await;
    assert!(!asked.recv().unwrap().contains(r#""topics":""#));
    let none = events("none");
    let asked_none = daemon(&none.daemon_socket, &[r#"{"result":"open"}"#]);
    served(
        &none,
        &get("/api/events?topics=", Some("hs_session=t"), None),
    )
    .await;
    assert!(asked_none.recv().unwrap().contains(r#""topics":"""#));
}

#[tokio::test]
async fn what_is_wrong_is_answered_before_a_stream_starts() {
    let events = events("wrong");
    assert_eq!(
        served(&events, &get("/api/events", None, None)).await.2,
        r#"{"error": "not signed in"}"#
    );
    let foreign = get(
        "/api/events",
        Some("hs_session=t"),
        Some("http://evil.example"),
    );
    assert_eq!(served(&events, &foreign).await.0, 403);
    // an empty Origin is no Origin, as `if self.headers.get("Origin")` reads it
    let socket_away = get("/api/events", Some("hs_session=t"), Some(""));
    let (status, _headers, body) = served(&events, &socket_away).await;
    assert_eq!(status, 503);
    assert!(body.starts_with(r#"{"code": "daemon.away""#), "{body}");
}

#[tokio::test]
async fn too_many_streams_is_a_503() {
    let full = events("full");
    let _asked = daemon(&full.daemon_socket, &[r#"{"result":"full"}"#]);
    let (status, _headers, body) =
        served(&full, &get("/api/events", Some("hs_session=t"), None)).await;
    assert_eq!(
        (status, body.as_str()),
        (503, r#"{"error": "too many open streams"}"#)
    );
}

#[tokio::test]
async fn topics_that_are_none_are_a_400() {
    let bad = events("bad");
    let _asked = daemon(&bad.daemon_socket, &[r#"{"result":"bad-topics"}"#]);
    let (status, _headers, body) = served(
        &bad,
        &get("/api/events?topics=a%20b", Some("hs_session=t"), None),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(
        body,
        r#"{"error": "topics must be a comma separated list of topic names."}"#
    );
}

#[tokio::test]
async fn a_session_that_is_gone_is_a_401() {
    let signed_out = events("signed-out");
    let _asked = daemon(
        &signed_out.daemon_socket,
        &[
            r#"{"result":"refused","refusal":{"outcome":"refused","status":401,"error":"not signed in"}}"#,
        ],
    );
    let (status, _headers, body) =
        served(&signed_out, &get("/api/events", Some("hs_session=t"), None)).await;
    assert_eq!(
        (status, body.as_str()),
        (401, r#"{"error": "not signed in"}"#)
    );
}

/// ADR 0039 rules 5 and 11: `after=` resumes, the header wins, and only an answer past the sign-in names the level.
#[tokio::test]
async fn after_resumes_and_the_header_wins() {
    for (name, header, wanted) in [("after", None, "7"), ("both", Some("9"), "9")] {
        let resumed = events(name);
        let asked = daemon(&resumed.daemon_socket, &[r#"{"result":"open"}"#]);
        let mut request = get("/api/events?after=7", Some("hs_session=t"), None);
        if let Some(value) = header {
            let value = hyper::header::HeaderValue::from_static(value);
            request.headers_mut().insert("last-event-id", value);
        }
        let (_status, headers, _body) = served(&resumed, &request).await;
        assert!(headers.contains_key("x-hs-api-level"));
        let line = asked.recv().unwrap();
        let part = format!(r#""last_event_id":"{wanted}""#);
        assert!(line.contains(&part), "{part} in {line}");
    }
    let signed_out = events("out");
    let (_status, headers, _body) = served(&signed_out, &get("/api/events", None, None)).await;
    assert!(!headers.contains_key("x-hs-api-level"));
}

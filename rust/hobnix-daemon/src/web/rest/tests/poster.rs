//! `GET /api/poster/<file>`: the session gate, the name as the browser sent it, and the bytes the daemon sends as base64.

use super::*;
use hobnix_core::pair::b64;

pub(super) async fn fetched(changes: &Changes, request: Request<Full<Bytes>>) -> Response<Bytes> {
    let client = Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    };
    let verb = verb(&request).unwrap();
    let group = Rest {
        daemon_socket: changes.daemon_socket.clone(),
    };
    let response = serve(
        verb,
        request,
        &client,
        &group,
        Journal::new(Level::Error),
        1,
    )
    .await;
    let (head, body) = response.into_parts();
    Response::from_parts(head, body.collect().await.unwrap().to_bytes())
}

#[test]
fn only_a_get_of_a_file_name_is_a_poster() {
    assert_eq!(
        verb(&get("/api/poster/poster-a.png", false)),
        Some(Verb::Poster)
    );
    let head = Request::builder()
        .method(Method::HEAD)
        .uri("/api/poster/x")
        .body(())
        .unwrap();
    assert_eq!(verb(&head), Some(Verb::Poster));
    let post = Request::builder()
        .method(Method::POST)
        .uri("/api/poster/x")
        .body(())
        .unwrap();
    assert_eq!(verb(&post), None);
}

#[tokio::test]
async fn without_a_session_it_is_a_401_and_the_daemon_is_not_asked() {
    let changes = changes("poster-401");
    let asked = daemon(&changes.daemon_socket, OK);
    let response = fetched(&changes, get("/api/poster/poster-a.png", false)).await;
    assert_eq!(response.status(), 401);
    assert_eq!(response.body().as_ref(), br#"{"error": "not signed in"}"#);
    assert!(asked.try_recv().is_err());
}

#[tokio::test]
async fn the_bytes_come_back_with_the_headers_of_the_daemon_and_the_name_is_decoded() {
    let changes = changes("poster-ok");
    let reply: &'static str = Box::leak(
        format!(
            r#"{{"result":"file","content_type":"image/png","headers":[["Content-Disposition","inline; filename=\"poster-a b.png\""],["Cache-Control","private, max-age=300"]],"data":"{}"}}"#,
            b64(&[137, 80, 78, 71, 0, 255])
        )
        .into_boxed_str(),
    );
    let asked = daemon(&changes.daemon_socket, reply);
    let response = fetched(&changes, get("/api/poster/poster-a%20b.png", true)).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.body().as_ref(), [137, 80, 78, 71, 0, 255]);
    let headers = response.headers();
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(headers["content-length"], "6");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(
        headers["content-disposition"],
        "inline; filename=\"poster-a b.png\""
    );
    let cache: Vec<_> = headers.get_all("cache-control").iter().collect();
    assert_eq!(cache, ["no-store", "private, max-age=300"]);
    let line = asked.recv().unwrap();
    assert!(
        line.contains(r#""op":"file""#) && line.contains(r#""name":"poster-a b.png""#),
        "{line}"
    );
}

#[tokio::test]
async fn a_missing_file_and_a_wrong_type_are_answered_as_they_are() {
    let changes = changes("poster-404");
    let _first = daemon(
        &changes.daemon_socket,
        r#"{"result":"answer","code":404,"body":{"error":"no such poster"}}"#,
    );
    let response = fetched(&changes, get("/api/poster/nope", true)).await;
    assert_eq!(response.status(), 404);
    assert_eq!(response.body().as_ref(), br#"{"error": "no such poster"}"#);
    let odd = self::changes("poster-type");
    let _second = daemon(
        &odd.daemon_socket,
        r#"{"result":"file","content_type":"text/html","headers":[],"data":""}"#,
    );
    assert_eq!(
        fetched(&odd, get("/api/poster/x", true)).await.status(),
        502
    );
}

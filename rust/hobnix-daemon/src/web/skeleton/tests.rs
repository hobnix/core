use super::*;
use http_body_util::BodyExt;
use hyper::header::AUTHORIZATION;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;

/// A frontend folder and a socket path; removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let base = std::env::temp_dir().join(format!("hobnix-skel-{name}-{}", std::process::id()));
        let _gone = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("dist/assets")).unwrap();
        fs::write(
            base.join("dist/index.html"),
            "<head><meta name=\"hs-hello\" content=\"\" /></head>",
        )
        .unwrap();
        Folder(base)
    }

    fn skeleton(&self) -> Skeleton {
        Skeleton {
            root: self.0.join("dist"),
            daemon_socket: self.0.join("web.sock"),
            away: Away::default(),
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}

/// A daemon on the folder's socket that answers `page` with the terminal on and the accent `#e11d48`, and `facts` with one line.
fn daemon(folder: &Folder) {
    let listener = UnixListener::bind(folder.0.join("web.sock")).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut hello, mut asked) = (String::new(), String::new());
            reader.read_line(&mut hello).unwrap();
            reader.read_line(&mut asked).unwrap();
            let value = if asked.contains("\"page\"") {
                r##"{"accent":"#e11d48","terminal":true,"locked":false,"domain":null,"local_user":"adminuser","setup_open":true}"##
            } else {
                r#"[{"dot":"ok","text":"Pool healthy"}]"#
            };
            let reply = format!("{{\"protocol\":1}}\n{{\"status\":\"ok\",\"value\":{value}}}\n");
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
}

fn get(path: &str) -> Request<()> {
    Request::builder()
        .uri(path)
        .header(HOST, "homebox:8480")
        .body(())
        .unwrap()
}

async fn served(folder: &Folder, path: &str) -> (StatusCode, hyper::HeaderMap, String) {
    served_by(&folder.skeleton(), path).await
}

async fn served_by(skeleton: &Skeleton, path: &str) -> (StatusCode, hyper::HeaderMap, String) {
    let request = get(path);
    let route = route(&request).unwrap();
    let client = Client {
        address: "192.168.1.5".to_string(),
        is_https: false,
    };
    let response = serve(
        route,
        &request,
        &client,
        skeleton,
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

fn cache(headers: &hyper::HeaderMap) -> Vec<&str> {
    headers
        .get_all(header::CACHE_CONTROL)
        .iter()
        .map(|value| value.to_str().unwrap())
        .collect()
}

#[test]
fn the_routes_of_the_skeleton() {
    assert_eq!(route(&get("/api/hello?x=1")), Some(Route::Hello));
    assert_eq!(route(&get("/theme.css")), Some(Route::Theme));
    assert_eq!(route(&get("/favicon.svg")), Some(Route::Favicon));
    assert_eq!(
        route(&get("/disks/a%20b")),
        Some(Route::Static("/disks/a b".to_string()))
    );
    for forwarded in [
        "/api/session",
        "/api/",
        "//evil/x",
        "http://homebox/theme.css",
        "/a%00b",
    ] {
        assert_eq!(route(&get(forwarded)), None, "{forwarded}");
    }
    let post = Request::builder()
        .method(Method::POST)
        .uri("/theme.css")
        .body(())
        .unwrap();
    assert_eq!(route(&post), None);
    let bearer = Request::builder()
        .uri("/theme.css")
        .header(AUTHORIZATION, "BEARER hx_1")
        .body(())
        .unwrap();
    assert_eq!(route(&bearer), None);
}

#[tokio::test]
async fn without_the_daemon_the_page_still_loads() {
    let folder = Folder::new("away");
    let (page_status, page_headers, page) = served(&folder, "/").await;
    assert_eq!(
        (page_status, page.as_str()),
        (
            StatusCode::OK,
            "<head><meta name=\"hs-hello\" content=\"\" /></head>"
        )
    );
    assert_eq!(cache(&page_headers), ["no-store", "no-cache"]);
    assert_eq!(page_headers[header::CONTENT_SECURITY_POLICY], reply::CSP);
    let (css_status, _, css) = served(&folder, "/theme.css").await;
    assert_eq!(
        (css_status, css),
        (StatusCode::OK, theme::theme_css(theme::DEFAULT_ACCENT))
    );
    let (hello_status, hello_headers, hello) = served(&folder, "/api/hello").await;
    assert_eq!(hello_status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(cache(&hello_headers), ["no-store"]);
    let refused: serde_json::Value = serde_json::from_str(&hello).unwrap();
    assert_eq!(refused["code"], "daemon.away");
    let (asset_status, _, asset) = served(&folder, "/assets/x.js").await;
    assert_eq!(
        (asset_status, asset.as_str()),
        (StatusCode::NOT_FOUND, r#"{"error": "not found"}"#)
    );
}

/// A daemon on the folder's socket that accepts every connection and never answers; the connections stay open until the test ends.
fn stalled(folder: &Folder) {
    let listener = UnixListener::bind(folder.0.join("web.sock")).unwrap();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            held.push(stream);
        }
    });
}

#[tokio::test]
async fn a_daemon_that_stalls_costs_one_short_wait_not_one_per_request() {
    let folder = Folder::new("stalled");
    stalled(&folder);
    let skeleton = folder.skeleton();
    let first = Instant::now();
    let (status, _, page) = served_by(&skeleton, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("content=\"\""), "{page}");
    assert!(
        first.elapsed() < LOOKUP_TIMEOUT * 2,
        "{:?}",
        first.elapsed()
    );
    let later = Instant::now();
    for path in ["/", "/theme.css", "/favicon.svg", "/disks/a"] {
        assert_eq!(served_by(&skeleton, path).await.0, StatusCode::OK, "{path}");
    }
    let (hello_status, _, hello) = served_by(&skeleton, "/api/hello").await;
    assert_eq!(hello_status, StatusCode::SERVICE_UNAVAILABLE);
    let refused: serde_json::Value = serde_json::from_str(&hello).unwrap();
    assert_eq!(refused["code"], "daemon.away");
    assert!(
        later.elapsed() < Duration::from_millis(500),
        "{:?}",
        later.elapsed()
    );
}

#[tokio::test]
async fn hello_of_a_stalled_daemon_is_503_within_the_short_wait() {
    let folder = Folder::new("stalled-hello");
    stalled(&folder);
    let started = Instant::now();
    let (status, _, hello) = served_by(&folder.skeleton(), "/api/hello").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(hello.contains("daemon.away"), "{hello}");
    assert!(
        started.elapsed() < LOOKUP_TIMEOUT * 2,
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn with_the_daemon_the_values_reach_the_answers() {
    let folder = Folder::new("here");
    daemon(&folder);
    let (_, page_headers, page) = served(&folder, "/index.html").await;
    assert!(
        page.contains("content=\"{&quot;locked&quot;: false, &quot;domain&quot;: null,"),
        "{page}"
    );
    assert!(
        page_headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("wss://homebox:8480 ws://homebox:8480;")
    );
    let (_, svg_headers, svg) = served(&folder, "/favicon.svg").await;
    assert!(svg.contains("stroke=\"#e11d48\""));
    assert_eq!(svg_headers[header::CONTENT_TYPE], "image/svg+xml");
    let (status, _, hello) = served(&folder, "/api/hello").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        hello.ends_with(
            r#""setup": {"open": true}, "facts": [{"dot": "ok", "text": "Pool healthy"}]}"#
        ),
        "{hello}"
    );
}

//! The forwarder against a fake `web-serve.py` on a temporary Unix socket: bodies, a stream, an upgrade, the forwarded headers, the
//! Host check and a backend that is away.

use super::super::client::Proxies;
use super::super::config::StartValues;
use super::super::host::HostNames;
use super::super::listen::{Context, HEAD_LIMIT, serve};
use crate::journal::Journal;
use hobnix_core::log::Level;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Frame, Incoming};
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixListener};
use tokio::sync::{Notify, mpsc, watch};

type UpBody = BoxBody<Bytes, Infallible>;

/// A body of frames that the fake backend hands over one by one.
struct Frames(mpsc::Receiver<Bytes>);

impl hyper::body::Body for Frames {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0
            .poll_recv(cx)
            .map(|frame| frame.map(|data| Ok(Frame::data(data))))
    }
}

fn header(request: &Request<Incoming>, name: &str) -> String {
    request
        .headers()
        .get_all(name)
        .iter()
        .map(|value| value.to_str().unwrap().to_string())
        .collect::<Vec<_>>()
        .join("|")
}

/// The fake `web-serve.py`: `/sse` streams two frames (the second after `next`), an `Upgrade` echoes five bytes, anything else answers
/// what it got.
async fn answer(
    mut request: Request<Incoming>,
    next: Arc<Notify>,
) -> Result<Response<UpBody>, Infallible> {
    if request.uri().path() == "/sse" {
        let (frames, body) = mpsc::channel(4);
        frames.send(Bytes::from("data: one\n\n")).await.unwrap();
        tokio::spawn(async move {
            next.notified().await;
            frames.send(Bytes::from("data: two\n\n")).await.unwrap();
        });
        return Ok(Response::new(BodyExt::boxed(Frames(body))));
    }
    if request.headers().contains_key("upgrade") {
        let upgrade = hyper::upgrade::on(&mut request);
        tokio::spawn(async move {
            let mut io = TokioIo::new(upgrade.await.unwrap());
            let mut got = [0; 5];
            io.read_exact(&mut got).await.unwrap();
            io.write_all(&got).await.unwrap();
        });
        let mut response = Response::new(Full::new(Bytes::new()).boxed());
        *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        response
            .headers_mut()
            .insert("connection", "upgrade".parse().unwrap());
        response
            .headers_mut()
            .insert("upgrade", "echo".parse().unwrap());
        return Ok(response);
    }
    let seen = format!(
        "{} {}\nhost={}\norigin={}\nxff={}\nxfp={}\n",
        request.method(),
        request.uri(),
        header(&request, "host"),
        header(&request, "origin"),
        header(&request, "x-forwarded-for"),
        header(&request, "x-forwarded-proto"),
    );
    let body = request.into_body().collect().await.unwrap().to_bytes();
    let mut text = seen.into_bytes();
    text.extend_from_slice(&body);
    let mut response = Response::new(Full::new(Bytes::from(text)).boxed());
    response
        .headers_mut()
        .insert("x-backend", "python".parse().unwrap());
    Ok(response)
}

async fn backend(path: PathBuf, next: Arc<Notify>) {
    let listener = UnixListener::bind(path).unwrap();
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let next = Arc::clone(&next);
        let service = service_fn(move |request| answer(request, Arc::clone(&next)));
        tokio::spawn(
            hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades(),
        );
    }
}

struct Setup {
    address: SocketAddr,
    next: Arc<Notify>,
    stop: watch::Sender<bool>,
    dir: PathBuf,
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.stop.send_replace(true);
        std::fs::remove_dir_all(&self.dir).unwrap_or_default();
    }
}

async fn setup(name: &str, with_backend: bool) -> Setup {
    let dir = std::env::temp_dir().join(format!("hobnix-web-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("legacy.sock");
    let next = Arc::new(Notify::new());
    if with_backend {
        tokio::spawn(backend(socket.clone(), Arc::clone(&next)));
    }
    let values = StartValues {
        host_name: "homebox".to_string(),
        ..StartValues::default()
    };
    let proxies = Proxies {
        is_secure: false,
        is_proxy_trusted: false,
    };
    let context = Context::new(
        proxies,
        HostNames::new(&values),
        Journal::new(Level::Error),
        socket,
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, shutdown) = watch::channel(false);
    tokio::spawn(serve(listener, Arc::new(context), shutdown));
    // the backend binds its socket in its own task
    while with_backend && !Path::new(&dir.join("legacy.sock")).exists() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Setup {
        address,
        next,
        stop,
        dir,
    }
}

async fn send(address: SocketAddr, request: Request<Full<Bytes>>) -> Response<Incoming> {
    let stream = TcpStream::connect(address).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection.with_upgrades());
    sender.send_request(request).await.unwrap()
}

fn request(method: &str, target: &str, host: &str, body: &str) -> Request<Full<Bytes>> {
    Request::builder()
        .method(method)
        .uri(target)
        .header("host", host)
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}

async fn text(response: Response<Incoming>) -> String {
    String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap()
}

async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), work)
        .await
        .expect("in time")
}

#[tokio::test]
async fn get_and_post_reach_the_backend_with_their_bodies() {
    within(async {
        let setup = setup("bodies", true).await;
        let got = send(
            setup.address,
            request("GET", "/api/hello?x=1", "homebox:8480", ""),
        )
        .await;
        assert_eq!(got.status(), StatusCode::OK);
        assert_eq!(got.headers()["x-backend"], "python");
        assert!(
            text(got)
                .await
                .starts_with("GET /api/hello?x=1\nhost=homebox:8480\n")
        );
        let body = "{\"user\": \"anna\"}".repeat(1000);
        let mut post = request("POST", "/api/login", "homebox", &body);
        post.headers_mut()
            .insert("origin", "http://homebox".parse().unwrap());
        let echoed = text(send(setup.address, post).await).await;
        assert!(
            echoed.starts_with("POST /api/login\nhost=homebox\norigin=http://homebox\n"),
            "{echoed}"
        );
        assert!(echoed.ends_with(&body));
    })
    .await;
}

#[tokio::test]
async fn forged_forwarded_headers_are_replaced() {
    within(async {
        let setup = setup("forged", true).await;
        let mut forged = request("GET", "/", "homebox", "");
        forged
            .headers_mut()
            .append("x-forwarded-for", "6.6.6.6".parse().unwrap());
        forged
            .headers_mut()
            .append("x-forwarded-for", "7.7.7.7".parse().unwrap());
        forged
            .headers_mut()
            .insert("x-forwarded-proto", "https".parse().unwrap());
        let got = text(send(setup.address, forged).await).await;
        assert!(got.contains("\nxff=127.0.0.1\nxfp=http\n"), "{got}");
    })
    .await;
}

#[tokio::test]
async fn a_stream_arrives_frame_by_frame_before_it_ends() {
    within(async {
        let setup = setup("stream", true).await;
        let mut body = send(setup.address, request("GET", "/sse", "homebox", ""))
            .await
            .into_body();
        let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(first, "data: one\n\n");
        setup.next.notify_one();
        let second = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(second, "data: two\n\n");
    })
    .await;
}

#[tokio::test]
async fn an_upgrade_carries_bytes_both_ways() {
    within(async {
        let setup = setup("upgrade", true).await;
        let mut upgrade = request("GET", "/api/terminal/ws", "homebox", "");
        upgrade
            .headers_mut()
            .insert("connection", "upgrade".parse().unwrap());
        upgrade
            .headers_mut()
            .insert("upgrade", "echo".parse().unwrap());
        let got = send(setup.address, upgrade).await;
        assert_eq!(got.status(), StatusCode::SWITCHING_PROTOCOLS);
        let mut io = TokioIo::new(hyper::upgrade::on(got).await.unwrap());
        io.write_all(b"hello").await.unwrap();
        let mut back = [0; 5];
        io.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"hello");
    })
    .await;
}

#[tokio::test]
async fn a_foreign_host_gets_421_and_is_not_forwarded() {
    within(async {
        let setup = setup("host", true).await;
        for method in ["GET", "POST", "HEAD"] {
            let got = send(setup.address, request(method, "/", "evil.example.com", "")).await;
            assert_eq!(got.status(), StatusCode::MISDIRECTED_REQUEST, "{method}");
            assert!(!got.headers().contains_key("x-backend"));
            let length = super::reply::UNKNOWN_HOST.len().to_string();
            assert_eq!(got.headers()["content-length"], length.as_str());
            let body = text(got).await;
            let expected = if method == "HEAD" {
                ""
            } else {
                super::reply::UNKNOWN_HOST
            };
            assert_eq!(body, expected, "{method}");
        }
        // web-serve.py answers other methods without a Host check
        let got = send(setup.address, request("PUT", "/", "evil.example.com", "")).await;
        assert_eq!(got.headers()["x-backend"], "python");
    })
    .await;
}

#[tokio::test]
async fn a_backend_that_is_away_gives_502() {
    within(async {
        let setup = setup("away", false).await;
        let got = send(setup.address, request("GET", "/", "homebox", "")).await;
        assert_eq!(got.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(text(got).await, super::reply::BACKEND_AWAY);
    })
    .await;
}

#[tokio::test]
async fn an_oversized_head_is_refused() {
    within(async {
        let setup = setup("oversized", true).await;
        // hyper refuses once its buffer holds HEAD_LIMIT bytes of an unfinished head; one read takes at most HEAD_LIMIT, so a head
        // of twice the limit is always refused (a smaller one may reach web-serve.py, which refuses a line over 64 KiB itself)
        let mut big = request("GET", "/", "homebox", "");
        big.headers_mut()
            .insert("x-big", "a".repeat(2 * HEAD_LIMIT).parse().unwrap());
        let got = send(setup.address, big).await;
        assert_eq!(got.status(), StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE);
        assert!(!got.headers().contains_key("x-backend"));
    })
    .await;
}

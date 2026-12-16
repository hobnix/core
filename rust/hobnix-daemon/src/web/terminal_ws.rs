//! The WebSocket of the browser terminal in Rust (#1432 step 6b, `streams` in `webRustRoutes`): `GET /api/terminal/ws?ticket=...` of
//! scripts/web-serve.py (`_terminal_ws`). This side holds the browser's connection: it checks the origin and the handshake, asks the
//! daemon to open the terminal the ticket was made for, answers `101` and then speaks RFC 6455 with the page, byte for byte as
//! `scripts/web_terminal.py` does. The ticket, the session, the limits and the shell are the daemon's; nothing typed or printed is logged.
//! A request with `Authorization: Bearer` stays with web-serve.py.

use super::client::Client;
use super::daemon::{self, DaemonError, Lines};
use super::reads::{away, query, respond};
use super::reply::{self, Body};
use super::signin::body::same_origin;
use super::signin::session_cookie;
use super::text::{header_text, is_bearer};
use super::websocket::{
    Message, Parser, accept_key, binary_frame, close_frame, pong_frame, valid_key,
};
use crate::journal::Journal;
use hobnix_core::api::socket::{
    Credential, Request as DaemonRequest, TerminalInput, TerminalLine, TerminalOpenRequest,
    TerminalOpened,
};
use hobnix_core::log::Level;
use hobnix_core::pair::{b64, unb64};
use hyper::header::{CONNECTION, UPGRADE};
use hyper::upgrade::OnUpgrade;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

/// What the group needs, read once at start.
#[derive(Debug, Clone)]
pub(crate) struct TerminalWs {
    /// The daemon's web socket (`HS_WEB_DAEMON_SOCKET`).
    pub(crate) daemon_socket: PathBuf,
}

/// Lines of the daemon the page may fall behind by.
const BACKLOG: usize = 64;
/// How long a frame may take to be written to the page (`settimeout(15)` of `scripts/web_terminal.py`).
const WRITE_WAIT: Duration = Duration::from_secs(15);
/// The close codes of the page that are ours (`CLOSE_NORMAL` of `scripts/web_terminal.py`).
const CLOSE_NORMAL: u16 = 1000;

/// True when this group answers `request`.
pub(crate) fn is_terminal_ws<B>(request: &Request<B>) -> bool {
    let uri = request.uri();
    request.method() == Method::GET
        && uri.path() == "/api/terminal/ws"
        && uri.scheme().is_none()
        && uri.authority().is_none()
        && !is_bearer(request.headers())
}

/// True for the headers of a WebSocket handshake (`Upgrade`, `Connection`, version 13, a good key).
fn is_handshake<B>(request: &Request<B>) -> bool {
    let headers = request.headers();
    let upgrade = header_text(headers, UPGRADE).eq_ignore_ascii_case("websocket");
    let connection = header_text(headers, CONNECTION)
        .to_ascii_lowercase()
        .contains("upgrade");
    upgrade
        && connection
        && header_text(headers, "sec-websocket-version") == "13"
        && valid_key(&header_text(headers, "sec-websocket-key"))
}

/// One terminal.
pub(crate) async fn serve<B>(
    mut request: Request<B>,
    client: &Client,
    group: &TerminalWs,
    journal: Journal,
    id: u64,
) -> Response<Body>
where
    B: Send + 'static,
{
    if !same_origin(request.headers()) {
        return respond(403, &json!({"error": "origin"}), &[], client);
    }
    if !is_handshake(&request) {
        return respond(
            400,
            &json!({"error": "need a WebSocket upgrade"}),
            &[],
            client,
        );
    }
    let Some(token) = session_cookie(request.headers()) else {
        return respond(403, &json!({"error": "ticket"}), &[], client);
    };
    let pairs = query::parse_qs(request.uri().query().unwrap_or_default());
    let ticket = pairs
        .iter()
        .find(|(name, _)| name == "ticket")
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
    let key = header_text(request.headers(), "sec-websocket-key");
    let asked = DaemonRequest::TerminalOpen(TerminalOpenRequest {
        credential: Credential::Cookie { token, csrf: None },
        client: client.address.clone(),
        ticket,
    });
    let socket = group.daemon_socket.clone();
    let opened = tokio::task::spawn_blocking(move || open(&socket, &asked)).await;
    match opened {
        Ok(Ok((lines, TerminalOpened::Open))) => {
            let upgrade = hyper::upgrade::on(&mut request);
            tokio::spawn(bridge(upgrade, lines, journal, id));
            switching(&key)
        }
        Ok(Ok((_, refused))) => refusal(&refused, client),
        Ok(Err(error)) => failed(&error, journal, id, client),
        Err(joined) => failed(
            &DaemonError::Away(std::io::Error::other(joined)),
            journal,
            id,
            client,
        ),
    }
}

fn open(
    socket: &std::path::Path,
    asked: &DaemonRequest,
) -> Result<(Lines, TerminalOpened), DaemonError> {
    // a terminal says nothing while nobody types: no silence limit
    let mut lines = daemon::open_lines_within(socket, asked, None)?;
    let opened = lines.read::<TerminalOpened>()?.ok_or_else(|| {
        DaemonError::Away(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
    })?;
    Ok((lines, opened))
}

/// The `101` that opens the WebSocket.
fn switching(key: &str) -> Response<Body> {
    let mut response = Response::new(reply::full(Vec::new()));
    *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let headers = response.headers_mut();
    headers.insert(
        UPGRADE,
        hyper::header::HeaderValue::from_static("websocket"),
    );
    headers.insert(
        CONNECTION,
        hyper::header::HeaderValue::from_static("Upgrade"),
    );
    if let Ok(accept) = hyper::header::HeaderValue::from_str(&accept_key(key)) {
        headers.insert("sec-websocket-accept", accept);
    }
    response
}

/// The answers of `_terminal_ws` before the upgrade.
fn refusal(refused: &TerminalOpened, client: &Client) -> Response<Body> {
    let said = |status: u16, text: &str| respond(status, &json!({ "error": text }), &[], client);
    match refused {
        TerminalOpened::Off => said(
            403,
            "Switch on the browser terminal under Settings > Users and access.",
        ),
        TerminalOpened::Ticket => said(403, "ticket"),
        TerminalOpened::Locked => said(409, "The storage is locked."),
        TerminalOpened::TooMany => said(429, "Too many terminals are open."),
        TerminalOpened::Failed => said(500, "The terminal could not be started."),
        // the daemon says `open` only when it is: a line of another shape is a daemon that is not understood
        TerminalOpened::Open => away(&DaemonError::TooLong, client),
    }
}

fn failed(error: &DaemonError, journal: Journal, id: u64, client: &Client) -> Response<Body> {
    journal.write(
        Level::Warn,
        "daemon_away",
        &[
            ("request", &id.to_string()),
            ("route", "terminal"),
            ("error", &error.to_string()),
        ],
    );
    away(error, client)
}

/// A text message of the page as a new size: `{"type": "resize", "cols": n, "rows": n}` with whole numbers; anything else is ignored. The
/// daemon checks the bounds.
fn resize_of(text: &str) -> Option<TerminalInput> {
    let object = serde_json::from_str::<Value>(text).ok()?;
    let object = object.as_object()?;
    (object.get("type")?.as_str()? == "resize").then_some(())?;
    Some(TerminalInput::Resize {
        columns: object.get("cols")?.as_i64()?,
        rows: object.get("rows")?.as_i64()?,
    })
}

/// What the loop does with a line of the daemon.
enum Outcome {
    Continue,
    End(&'static str),
}

/// Speaks WebSocket with the page and lines with the daemon until one side is done.
async fn bridge(upgrade: OnUpgrade, lines: Lines, journal: Journal, id: u64) {
    let Ok(upgraded) = upgrade.await else {
        return;
    };
    let (mut reader, mut writer) = tokio::io::split(TokioIo::new(upgraded));
    let Ok(stream) = lines.writer() else {
        return;
    };
    let (inputs, input_lines) = channel::<TerminalInput>();
    std::thread::spawn(move || write_inputs(&stream, &input_lines));
    let (output_tx, mut output_rx) = mpsc::channel::<TerminalLine>(BACKLOG);
    tokio::task::spawn_blocking(move || read_lines(lines, &output_tx));
    let mut parser = Parser::new();
    let mut chunk = vec![0_u8; 16 << 10];
    let why = loop {
        tokio::select! {
            read = reader.read(&mut chunk) => {
                let count = match read {
                    Ok(count) if count > 0 => count,
                    Ok(_) | Err(_) => break "client left",
                };
                let received = parser.feed(chunk.get(..count).unwrap_or_default());
                match received {
                    Ok(messages) => {
                        if let Outcome::End(why) = page_messages(messages, &inputs, &mut writer).await {
                            break why;
                        }
                    }
                    Err(refused) => {
                        send(&mut writer, &close_frame(refused.code, refused.reason)).await;
                        break "protocol error";
                    }
                }
            }
            line = output_rx.recv() => match line {
                Some(TerminalLine::Output { data }) => {
                    let bytes = unb64(&data).unwrap_or_default();
                    if !send(&mut writer, &binary_frame(&bytes)).await {
                        break "client left";
                    }
                }
                Some(TerminalLine::End { code, reason }) => {
                    send(&mut writer, &close_frame(code, &reason)).await;
                    break "closed";
                }
                None => break "error",
            }
        }
    };
    journal.write(
        Level::Debug,
        "terminal_ws_ended",
        &[("request", &id.to_string()), ("why", why)],
    );
}

/// What the page sent, handed on: bytes typed and new sizes to the daemon, a ping answered, a close answered.
async fn page_messages<W: AsyncWriteExt + Unpin>(
    messages: Vec<Message>,
    inputs: &Sender<TerminalInput>,
    writer: &mut W,
) -> Outcome {
    for message in messages {
        let handed = match message {
            Message::Close => {
                send(writer, &close_frame(CLOSE_NORMAL, "")).await;
                return Outcome::End("client closed");
            }
            Message::Ping(payload) => {
                send(writer, &pong_frame(&payload)).await;
                true
            }
            Message::Pong => true,
            Message::Binary(bytes) => inputs
                .send(TerminalInput::Input { data: b64(&bytes) })
                .is_ok(),
            Message::Text(text) => {
                resize_of(&text).is_none_or(|resize| inputs.send(resize).is_ok())
            }
        };
        if !handed {
            return Outcome::End("error");
        }
    }
    Outcome::Continue
}

/// Writes `frame` to the page; false when that failed or took too long.
async fn send<W: AsyncWriteExt + Unpin>(writer: &mut W, frame: &[u8]) -> bool {
    matches!(
        tokio::time::timeout(WRITE_WAIT, writer.write_all(frame)).await,
        Ok(Ok(()))
    )
}

/// Reads the lines of the daemon until it closes the connection; the end of the channel tells the loop.
fn read_lines(mut lines: Lines, output: &mpsc::Sender<TerminalLine>) {
    while let Ok(Some(line)) = lines.read::<TerminalLine>() {
        if output.blocking_send(line).is_err() {
            return;
        }
    }
}

/// Writes the lines of the page to the daemon; when the page is gone the connection is closed, which ends the terminal.
fn write_inputs(
    stream: &std::os::unix::net::UnixStream,
    inputs: &std::sync::mpsc::Receiver<TerminalInput>,
) {
    while let Ok(input) = inputs.recv() {
        if daemon::send_line(stream, &input).is_err() {
            break;
        }
    }
    if stream.shutdown(std::net::Shutdown::Both).is_err() {
        // the daemon closed it first
    }
}

#[cfg(test)]
mod tests;

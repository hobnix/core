//! The WebSocket of RFC 6455 as far as the browser terminal and the VM console use it (#1432 step 6b): the key of the handshake and the
//! frames. A port of the framing of `scripts/web_terminal.py` (`Parser`, `encode_frame`, `close_frame`), with the same limits and the
//! same close codes. Pure bytes: reading and writing the connection is the caller's.

mod sha1;

use hobnix_core::pair::{b64, unb64};
use sha1::sha1;

/// The text of RFC 6455 that the key of the handshake is joined with.
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// The most bytes of the payload of one frame, and of a message put together from several.
pub(crate) const MAX_FRAME: usize = 64 * 1024;
/// The longest payload of a control frame.
const MAX_CONTROL: usize = 125;

/// A client's opcodes.
const CONTINUATION: u8 = 0x0;
const TEXT: u8 = 0x1;
const BINARY: u8 = 0x2;
const CLOSE: u8 = 0x8;
const PING: u8 = 0x9;
const PONG: u8 = 0xA;

/// The close codes of a client that broke the protocol.
const CLOSE_PROTOCOL: u16 = 1002;
const CLOSE_BAD_TEXT: u16 = 1007;
const CLOSE_TOO_BIG: u16 = 1009;

/// `Sec-WebSocket-Accept` for the `Sec-WebSocket-Key` of a client.
pub(crate) fn accept_key(key: &str) -> String {
    b64(&sha1(format!("{key}{GUID}").as_bytes()))
}

/// True for a key of a handshake: 16 bytes as 24 characters of base64 (`valid_key`).
pub(crate) fn valid_key(key: &str) -> bool {
    let body = key.strip_suffix("==").unwrap_or_default();
    body.len() == 22
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
        && unb64(key).is_some_and(|bytes| bytes.len() == 16)
}

/// A frame that must close the connection: the code and the reason to tell the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProtocolError {
    pub(crate) code: u16,
    pub(crate) reason: &'static str,
}

const fn error(code: u16, reason: &'static str) -> ProtocolError {
    ProtocolError { code, reason }
}

/// A whole message of the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Message {
    /// Text, valid UTF-8.
    Text(String),
    /// Bytes.
    Binary(Vec<u8>),
    /// The client closes; its code and reason are not looked at.
    Close,
    /// A ping with its payload, to be answered with the same payload.
    Ping(Vec<u8>),
    /// An unasked pong, ignored.
    Pong,
}

/// A server frame (never masked, FIN set).
pub(crate) fn encode_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x80 | opcode];
    match u16::try_from(payload.len()) {
        Ok(length) if payload.len() < 126 => frame.push(length.to_be_bytes()[1]),
        Ok(length) => {
            frame.push(126);
            frame.extend_from_slice(&length.to_be_bytes());
        }
        Err(_) => {
            frame.push(127);
            frame.extend_from_slice(
                &u64::try_from(payload.len())
                    .unwrap_or(u64::MAX)
                    .to_be_bytes(),
            );
        }
    }
    frame.extend_from_slice(payload);
    frame
}

/// A frame with bytes for the page.
pub(crate) fn binary_frame(payload: &[u8]) -> Vec<u8> {
    encode_frame(BINARY, payload)
}

/// A pong that answers a ping.
pub(crate) fn pong_frame(payload: &[u8]) -> Vec<u8> {
    encode_frame(PONG, payload)
}

/// A close frame: `code` and at most 100 bytes of `reason`.
pub(crate) fn close_frame(code: u16, reason: &str) -> Vec<u8> {
    let mut payload = code.to_be_bytes().to_vec();
    let mut kept = reason.len().min(100);
    while !reason.is_char_boundary(kept) {
        kept -= 1;
    }
    payload.extend_from_slice(reason.get(..kept).unwrap_or_default().as_bytes());
    encode_frame(CLOSE, &payload)
}

/// What one look at the buffer found.
enum Step {
    /// A frame is not whole yet.
    Incomplete,
    /// A frame that is part of a message that is not whole.
    Partial,
    Message(Message),
}

/// The parser of the frames of a client: bytes in, whole messages out.
#[derive(Debug, Default)]
pub(crate) struct Parser {
    buffer: Vec<u8>,
    /// The opcode of the message that is being put together, and what it has so far.
    open: Option<u8>,
    data: Vec<u8>,
}

impl Parser {
    /// A parser with nothing read.
    pub(crate) fn new() -> Parser {
        Parser::default()
    }

    /// Adds `bytes` and gives every message that is whole now.
    ///
    /// # Errors
    /// A frame no client may send; the connection is closed with that code.
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ProtocolError> {
        self.buffer.extend_from_slice(bytes);
        let mut messages = Vec::new();
        loop {
            match self.one()? {
                Step::Incomplete => return Ok(messages),
                Step::Partial => {}
                Step::Message(message) => messages.push(message),
            }
        }
    }

    fn one(&mut self) -> Result<Step, ProtocolError> {
        let [first, second, rest @ ..] = self.buffer.as_slice() else {
            return Ok(Step::Incomplete);
        };
        let (finished, opcode, masked) = (first & 0x80 != 0, first & 0x0F, second & 0x80 != 0);
        if first & 0x70 != 0 {
            return Err(error(CLOSE_PROTOCOL, "reserved bits"));
        }
        if !matches!(opcode, CONTINUATION | TEXT | BINARY | CLOSE | PING | PONG) {
            return Err(error(CLOSE_PROTOCOL, "bad opcode"));
        }
        if !masked {
            return Err(error(CLOSE_PROTOCOL, "client frames must be masked"));
        }
        let (length, header): (usize, usize) = match second & 0x7F {
            126 => match rest
                .get(..2)
                .and_then(|bytes| <[u8; 2]>::try_from(bytes).ok())
            {
                Some(bytes) => (usize::from(u16::from_be_bytes(bytes)), 4),
                None => return Ok(Step::Incomplete),
            },
            127 => match rest
                .get(..8)
                .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
            {
                // a length that does not fit is over the limit all the same
                Some(bytes) => (
                    usize::try_from(u64::from_be_bytes(bytes)).unwrap_or(usize::MAX),
                    10,
                ),
                None => return Ok(Step::Incomplete),
            },
            short => (usize::from(short), 2),
        };
        if opcode >= CLOSE && (length > MAX_CONTROL || !finished) {
            return Err(error(CLOSE_PROTOCOL, "bad control frame"));
        }
        if length > MAX_FRAME {
            return Err(error(CLOSE_TOO_BIG, "frame too big"));
        }
        let Some(end) = header
            .checked_add(4)
            .and_then(|start| start.checked_add(length))
        else {
            return Err(error(CLOSE_TOO_BIG, "frame too big"));
        };
        let Some(frame) = self.buffer.get(..end) else {
            return Ok(Step::Incomplete);
        };
        let mask = frame.get(header..header + 4).unwrap_or_default().to_vec();
        let payload: Vec<u8> = frame
            .get(header + 4..)
            .unwrap_or_default()
            .iter()
            .zip(mask.iter().cycle())
            .map(|(byte, key)| byte ^ key)
            .collect();
        self.buffer.drain(..end);
        self.assemble(finished, opcode, payload)
    }

    /// A frame with its payload unmasked: a control message now, or a piece of the message that is being put together.
    fn assemble(
        &mut self,
        finished: bool,
        opcode: u8,
        payload: Vec<u8>,
    ) -> Result<Step, ProtocolError> {
        match opcode {
            CLOSE => return Ok(Step::Message(Message::Close)),
            PING => return Ok(Step::Message(Message::Ping(payload))),
            PONG => return Ok(Step::Message(Message::Pong)),
            CONTINUATION if self.open.is_none() => {
                return Err(error(CLOSE_PROTOCOL, "unexpected continuation"));
            }
            CONTINUATION => {}
            _ if self.open.is_some() => {
                return Err(error(CLOSE_PROTOCOL, "new message inside a fragmented one"));
            }
            _ => self.open = Some(opcode),
        }
        self.data.extend_from_slice(&payload);
        if self.data.len() > MAX_FRAME {
            return Err(error(CLOSE_TOO_BIG, "message too big"));
        }
        if !finished {
            return Ok(Step::Partial);
        }
        let data = std::mem::take(&mut self.data);
        Ok(Step::Message(match self.open.take() {
            Some(TEXT) => Message::Text(
                String::from_utf8(data)
                    .map_err(|_bad| error(CLOSE_BAD_TEXT, "text is not UTF-8"))?,
            ),
            _ => Message::Binary(data),
        }))
    }
}

#[cfg(test)]
mod tests;

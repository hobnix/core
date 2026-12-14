//! The public frames of the event stream `GET /api/events` (ADR 0039 rules 10 and 11, ADR 0005 rules 6 and 7): `domain`, `resync`, `beat`.
//! `changed`, `down` and `up` are internal (decision D6) and are not part of this type.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One row of the event log as a `domain` frame carries it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DomainEvent {
    /// The id of the row: strictly increasing, never reused (ADR 0005 rule 2); also the `id:` line of the frame.
    pub id: u64,
    /// When it happened, in seconds since 1970.
    pub time: i64,
    /// What wrote it, the part of the kind before the first dot.
    pub source: String,
    /// The kind (scripts/lib/event-kinds.tsv or a package's `[[events]]`).
    pub kind: String,
    /// What it is about; may be empty.
    pub subject: String,
    /// `info`, `warn` or `error`.
    pub level: String,
    /// The line a person reads; may be empty.
    pub text: String,
    /// The payload object of the kind, or null.
    pub payload: Option<Value>,
    /// The version of the row's shape; 1 until a later record needs another (ADR 0039 rule 12).
    #[serde(rename = "v", default = "first_version")]
    pub version: u32,
}

fn first_version() -> u32 {
    1
}

/// A public frame of the event stream.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// A row of the event log, with the row's id as the frame id.
    Domain(Box<DomainEvent>),
    /// The gap cannot be served: read the state again, the rows that follow continue from the newest id.
    Resync,
    /// Nothing came for a while; the stream is alive.
    Beat,
}

impl Frame {
    /// The name of the frame, its `event:` line.
    pub fn name(&self) -> &'static str {
        match self {
            Frame::Domain(_) => "domain",
            Frame::Resync => "resync",
            Frame::Beat => "beat",
        }
    }

    /// The frame id, its `id:` line: only a `domain` frame has one.
    pub fn id(&self) -> Option<u64> {
        match self {
            Frame::Domain(event) => Some(event.id),
            Frame::Resync | Frame::Beat => None,
        }
    }

    /// The JSON text of the `data:` line: the row of a `domain` frame, `{}` for the others.
    ///
    /// # Errors
    /// When the payload cannot be written as JSON (`serde_json` refuses a map with keys that are not text; a parsed payload has none).
    pub fn data(&self) -> serde_json::Result<String> {
        match self {
            Frame::Domain(event) => serde_json::to_string(event),
            Frame::Resync | Frame::Beat => Ok("{}".to_string()),
        }
    }

    /// The frame named `name` with the JSON text `data`; None for an internal or unknown name.
    ///
    /// # Errors
    /// When the data of a `domain` frame is not a row, or the data of another frame is not a JSON object.
    pub fn parse(name: &str, data: &str) -> serde_json::Result<Option<Frame>> {
        let frame = match name {
            "domain" => Frame::Domain(Box::new(serde_json::from_str(data)?)),
            "resync" => empty(data, Frame::Resync)?,
            "beat" => empty(data, Frame::Beat)?,
            _ => return Ok(None),
        };
        Ok(Some(frame))
    }
}

/// `frame` when `data` is a JSON object (its keys are not looked at: answers are open, ADR 0039 rule 7).
fn empty(data: &str, frame: Frame) -> serde_json::Result<Frame> {
    serde_json::from_str::<serde_json::Map<String, Value>>(data).map(|_| frame)
}

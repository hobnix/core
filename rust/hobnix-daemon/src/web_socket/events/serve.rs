//! The two lines of the socket that belong to the hub (#1431 step 6b): `events` opens a stream and then writes one line per item until the
//! page, hobnix-web or the session is gone (`_events` of scripts/web-serve.py), and `events-subscribe` changes the topics of an open stream
//! (`_events_subscribe`). The checks come in the order of Python: the session, the number of streams, the topics.

use super::{EventHub, Item, Stream, Subscribed};
use crate::web_socket::auth::Signin;
use hobnix_core::api::socket::{
    AuthOutcome, ChangeOutcome, Credential, EventsOpened, EventsRequest, EventsSubscribeRequest,
    StreamLine,
};
use hobnix_core::auth::sha256_hex;
use hobnix_core::db::events::{self, EventsAfter};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Silence before a beat (`events_ping`).
pub const PING: Duration = Duration::from_secs(15);

/// A stream ends after this long; the page reconnects (`HS_WEB_STREAM_HOURS`, 6).
const MAX_AGE: Duration = Duration::from_hours(6);

/// Rows a stream that comes back with `Last-Event-ID` gets replayed, else it is told to read again.
const REPLAY_ROWS: usize = 500;

/// Topics a stream may name (`MAX_STREAM_TOPICS`).
const MAX_TOPICS: usize = 256;

/// The longest topic word.
const TOPIC_LIMIT: usize = 128;

/// True for a topic word of a stream: `*`, or a name, `<topic>` or `<topic>:<arg>`.
fn is_topic(word: &str) -> bool {
    word == "*"
        || (word.len() <= TOPIC_LIMIT
            && word
                .bytes()
                .next()
                .is_some_and(|byte| byte.is_ascii_alphanumeric())
            && word
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.:@=-".contains(&byte)))
}

/// The topic set of a comma separated string or a list of names (`parse_topics`); None for anything else.
pub(crate) fn parse_topics(raw: &Value) -> Option<BTreeSet<String>> {
    let words: Vec<&str> = match raw {
        Value::String(text) => text.split(',').filter(|word| !word.is_empty()).collect(),
        Value::Array(items) => items.iter().map(Value::as_str).collect::<Option<_>>()?,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Object(_) => return None,
    };
    if words.len() > MAX_TOPICS || !words.iter().all(|word| is_topic(word)) {
        return None;
    }
    Some(words.into_iter().map(str::to_owned).collect())
}

/// Who owns a stream: the session, by a hash of its token, never the token.
fn owner_of(credential: &Credential) -> Option<String> {
    match credential {
        Credential::Cookie { token, .. } => Some(sha256_hex(token.expose())),
        Credential::Bearer { .. } => None,
    }
}

/// A bearer token may only plan and start changes.
fn token_refused() -> AuthOutcome {
    AuthOutcome::Refused {
        status: 403,
        error: "A token can only plan and start changes.".to_owned(),
        retry_after: None,
        bearer: false,
        required: None,
        role: None,
    }
}

/// An open stream and what it is told first.
#[derive(Debug)]
pub struct Opened {
    /// The stream.
    pub stream: Stream,
    /// What is written before the first item: `down` when the collector is down, then the replay after `Last-Event-ID`.
    pub first: Vec<StreamLine>,
    /// The newest event row `first` holds: a row up to it is not written again.
    pub sent: i64,
}

impl EventHub {
    /// Opens a stream for `request`: the session, the number of streams, the topics.
    ///
    /// # Errors
    /// The [`EventsOpened`] to answer with instead of `Open`.
    pub fn open_for(
        self: &Arc<EventHub>,
        signin: &Signin,
        request: &EventsRequest,
    ) -> Result<Opened, EventsOpened> {
        let Some(owner) = owner_of(&request.credential) else {
            return Err(EventsOpened::Refused {
                refusal: token_refused(),
            });
        };
        if let Err(refusal) = signin.authenticate(&request.credential, &request.client, false) {
            return Err(EventsOpened::Refused { refusal });
        }
        let topics = match request.topics.as_deref() {
            None => None,
            Some(text) => {
                Some(parse_topics(&Value::String(text.to_owned())).ok_or(EventsOpened::BadTopics)?)
            }
        };
        let sid = valid_sid(&request.sid);
        let stream = self.open(topics, sid, &owner).ok_or(EventsOpened::Full)?;
        self.wake_leases();
        let (first, sent) = self.first_lines(&request.last_event_id);
        Ok(Opened {
            stream,
            first,
            sent,
        })
    }

    fn first_lines(&self, last_event_id: &str) -> (Vec<StreamLine>, i64) {
        let mut lines = Vec::new();
        if self.collector_is_down() {
            lines.push(StreamLine::Down);
        }
        let mut sent = 0;
        let after = last_event_id.trim();
        if !after.is_empty()
            && after.bytes().all(|byte| byte.is_ascii_digit())
            && let (Ok(after), Some(file)) = (after.parse::<i64>(), self.event_file())
        {
            match events::read_events_after(&file, after, REPLAY_ROWS, true) {
                Ok(EventsAfter::Rows(rows)) => {
                    for row in rows {
                        sent = row.id;
                        lines.push(StreamLine::Domain { row: row.to_json() });
                    }
                }
                Ok(EventsAfter::Resync) => lines.push(StreamLine::Resync),
                Err(_) => {}
            }
        }
        (lines, sent)
    }
}

/// The `sid` of a page: 8 to 64 of `[A-Za-z0-9_-]`, else none.
fn valid_sid(sid: &str) -> &str {
    let plain = (8..=64).contains(&sid.len())
        && sid
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if plain { sid } else { "" }
}

/// The line of an item. A row up to `sent` was written already: None.
fn line_of(item: Item, sent: &mut i64) -> Option<StreamLine> {
    match item {
        Item::Changed { topic, generation } => Some(StreamLine::Changed { topic, generation }),
        Item::Domain(row) => {
            if row.id <= *sent {
                return None;
            }
            *sent = row.id;
            Some(StreamLine::Domain { row: row.to_json() })
        }
        Item::Resync => Some(StreamLine::Resync),
        Item::Down => Some(StreamLine::Down),
        Item::Up => Some(StreamLine::Up),
    }
}

/// Writes the lines of `opened` to `write` until it fails, the session is gone or the stream is 6 hours old.
pub fn run(
    opened: Opened,
    signin: &Signin,
    request: &EventsRequest,
    ping: Duration,
    mut write: impl FnMut(&StreamLine) -> io::Result<()>,
) {
    let Opened {
        stream,
        first,
        mut sent,
    } = opened;
    if first.iter().any(|line| write(line).is_err()) {
        return;
    }
    let started = Instant::now();
    while started.elapsed() < MAX_AGE {
        let item = stream.next(ping);
        // signed out, expired or locked: the stream ends, as the polling would get a 401
        if signin
            .authenticate(&request.credential, &request.client, false)
            .is_err()
        {
            return;
        }
        let line = match item {
            None => StreamLine::Beat,
            Some(item) => match line_of(item, &mut sent) {
                Some(line) => line,
                None => continue,
            },
        };
        if write(&line).is_err() {
            return;
        }
    }
}

/// The answer to a change of the topics of an open stream.
pub fn subscribe(
    hub: &EventHub,
    signin: &Signin,
    request: &EventsSubscribeRequest,
) -> ChangeOutcome {
    let Some(owner) = owner_of(&request.credential) else {
        return ChangeOutcome::Refused {
            refusal: token_refused(),
        };
    };
    if let Err(refusal) = signin.authenticate(&request.credential, &request.client, true) {
        return ChangeOutcome::Refused { refusal };
    }
    let sid = request
        .sid
        .as_str()
        .filter(|sid| !valid_sid(sid).is_empty());
    let topics = parse_topics(&request.topics);
    let (Some(sid), Some(topics)) = (sid, topics) else {
        return ChangeOutcome::Answer {
            code: 400,
            body: json!({"error": "Need sid (the stream id) and topics (a list of topic names)."}),
        };
    };
    match hub.subscribe(sid, &owner, &topics) {
        None => ChangeOutcome::Answer {
            code: 404,
            body: json!({"error": "No such open stream."}),
        },
        Some(Subscribed { generations, .. }) => {
            hub.wake_leases();
            ChangeOutcome::Answer {
                code: 200,
                body: json!({"ok": true, "count": topics.len(), "gens": generations}),
            }
        }
    }
}

#[cfg(test)]
mod tests;

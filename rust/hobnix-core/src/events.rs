//! Writing one row of the event log (docs/events.md, ADR 0005) with the rows and effects of `state-db.py emit` (hobnix/core#1336): the
//! insert and the retention in one transaction, then the datagram to the web server. scripts/state-db.py is the writer in use.

mod kinds;
pub mod notify;
mod payload;

pub use kinds::KindFiles;

use crate::Result;
use crate::db::history::HistoryDb;
use crate::db::history::events::{EventClass, NewEvent};
use crate::db::{StateDb, database_error};
use kinds::ShortLived;
use rusqlite::{Connection, TransactionBehavior, params};
use std::fmt;

/// The longest subject and text, in characters.
const LINE_MAX: usize = 500;
const SECONDS_PER_DAY: i64 = 86_400;

/// The name of a kind, `<source>.<kind>`: what stands before the first dot, and the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventName {
    source: String,
    kind: String,
}

impl EventName {
    /// `[a-z0-9]+(\.[a-z0-9][a-z0-9-]*)+`, else `None`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let (source, kind) = text.split_once('.')?;
        let is_source = !source.is_empty() && source.bytes().all(is_plain);
        let is_kind = kind.split('.').all(|part| {
            part.bytes().next().is_some_and(is_plain)
                && part.bytes().all(|byte| is_plain(byte) || byte == b'-')
        });
        (is_source && is_kind).then(|| Self {
            source: source.to_string(),
            kind: kind.to_string(),
        })
    }
}

impl fmt::Display for EventName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.source, self.kind)
    }
}

/// How serious an event is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// A fact.
    Info,
    /// Someone should look soon.
    Warn,
    /// Something failed.
    Error,
}

impl Level {
    /// The level written as `info`, `warn` or `error`, exactly so; None for any other text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "info" => Some(Self::Info),
            "warn" => Some(Self::Warn),
            "error" => Some(Self::Error),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

/// One event as the caller gives it. Subject, text and payload are brought into their stored form by [`emit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmitRequest {
    /// Which kind of event this is.
    pub name: EventName,
    /// What it is about, such as a pool, a disk or a job id; may be empty.
    pub subject: String,
    /// The line a person reads; may be empty.
    pub text: String,
    /// `None`: the level the kind has in its list.
    pub level: Option<Level>,
    /// Kept only when it is a JSON object, else stored as NULL.
    pub payload: Option<String>,
}

/// What the log keeps: the newest `keep` rows (a negative number: no limit), nothing older than `days`, and the package kinds with
/// their own retention not older than their days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    /// How many rows stay at most (`HS_EVENT_KEEP`).
    pub keep: i64,
    /// The age in days past which any row goes (`HS_EVENT_DAYS`).
    pub days: i64,
    /// The age limit of the package kinds declared `ephemeral` (`HS_EVENT_EPHEMERAL_DAYS`).
    pub ephemeral_days: i64,
    /// The age limit of the package kinds declared `metric` (`HS_EVENT_METRIC_DAYS`).
    pub metric_days: i64,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            keep: 5000,
            days: 90,
            ephemeral_days: 7,
            metric_days: 35,
        }
    }
}

/// White space as python's `str.strip` sees it: it counts the separators U+001C to U+001F, Rust does not.
fn is_space(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

/// `one_line` of state-db.py: every run of tabs and line breaks is one space, the ends are stripped, then the first 500 characters.
fn one_line(text: &str) -> String {
    // a break at an end leaves no space behind: the strip would remove it
    let words: Vec<&str> = text
        .split(['\t', '\r', '\n'])
        .filter(|word| !word.is_empty())
        .collect();
    let joined = words.join(" ");
    joined
        .trim_matches(is_space)
        .chars()
        .take(LINE_MAX)
        .collect()
}

/// The oldest time a row may have after `days`.
fn cutoff(now: i64, days: i64) -> i64 {
    now.saturating_sub(days.saturating_mul(SECONDS_PER_DAY))
}

/// `trim_events` of state-db.py: by count, by age, then the package kinds with their own retention.
fn trim(
    connection: &Connection,
    now: i64,
    retention: Retention,
    short_lived: &ShortLived,
) -> rusqlite::Result<()> {
    connection.execute(
        "DELETE FROM events WHERE id NOT IN (SELECT id FROM events ORDER BY id DESC LIMIT ?1)",
        [retention.keep],
    )?;
    connection.execute(
        "DELETE FROM events WHERE time < ?1",
        [cutoff(now, retention.days)],
    )?;
    let classes = [
        (&short_lived.ephemeral, retention.ephemeral_days),
        (&short_lived.metric, retention.metric_days),
    ];
    for (kinds, days) in classes {
        // the log stores source and kind apart: "pkg.x.y" is source "pkg", kind "x.y"
        for kind in kinds
            .iter()
            .filter_map(|kind_name| kind_name.strip_prefix("pkg."))
        {
            connection.execute(
                "DELETE FROM events WHERE source='pkg' AND kind=?1 AND time < ?2",
                params![kind, cutoff(now, days)],
            )?;
        }
    }
    Ok(())
}

/// Write the event with the time `now` and trim the log, in one transaction. The files are read before it begins. A busy database is
/// waited for (30 s); there is no second try. The caller pokes the web server
/// ([`crate::system::socket::poke`]) after a success.
///
/// # Errors
/// `Failed` with the `SQLite` message when the transaction cannot begin (another writer holds the database too long), or when the insert,
/// the retention or the commit fails. Nothing is written or removed then.
pub fn emit(
    db: &mut StateDb,
    now: i64,
    request: &EmitRequest,
    retention: Retention,
    files: &KindFiles,
) -> Result<()> {
    let level = request.level.unwrap_or_else(|| files.level(&request.name));
    let short_lived = files.short_lived();
    let payload = request.payload.as_deref().and_then(payload::normalise);
    let subject = one_line(&request.subject);
    let text = one_line(&request.text);
    // dropped without a commit (an error), the transaction rolls back
    let transaction = database_error(
        db.connection
            .transaction_with_behavior(TransactionBehavior::Immediate),
    )?;
    database_error(transaction.execute(
        "INSERT INTO events (time, kind, subject, text, source, level, payload) VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            now,
            request.name.kind,
            subject,
            text,
            request.name.source,
            level.as_str(),
            payload
        ],
    ))?;
    database_error(trim(&transaction, now, retention, &short_lived))?;
    database_error(transaction.commit())
}

/// The class stored with a row: for a core kind the one in `lib/event-classes.tsv` (`important`, `ephemeral`), for a package kind what
/// its package declared (`ephemeral`, `metric`), else `normal`.
fn class_of(name: &EventName, files: &KindFiles) -> EventClass {
    if name.source != "pkg" {
        return match files.core_class(name).as_deref() {
            Some("important") => EventClass::Important,
            Some("ephemeral") => EventClass::Ephemeral,
            _ => EventClass::Normal,
        };
    }
    let short_lived = files.short_lived();
    let full = name.to_string();
    if short_lived.ephemeral.contains(&full) {
        EventClass::Ephemeral
    } else if short_lived.metric.contains(&full) {
        EventClass::Metric
    } else {
        EventClass::Normal
    }
}

/// The same event as [`emit`], written to `history.db` (`historyStore = history`). Nothing is trimmed there yet. The caller pokes the web
/// server after a success.
///
/// # Errors
/// `Refused` when the old events were not moved first; `Failed` with the `SQLite` message when the insert fails.
pub fn emit_history(
    db: &mut HistoryDb,
    now: i64,
    request: &EmitRequest,
    files: &KindFiles,
) -> Result<()> {
    let level = request.level.unwrap_or_else(|| files.level(&request.name));
    let payload = request.payload.as_deref().and_then(payload::normalise);
    let subject = one_line(&request.subject);
    let text = one_line(&request.text);
    db.insert_event(&NewEvent {
        time: now,
        source: &request.name.source,
        kind: &request.name.kind,
        subject: &subject,
        text: &text,
        level: level.as_str(),
        payload: payload.as_deref(),
        class: class_of(&request.name, files),
    })
    .map(drop)
}

#[cfg(test)]
mod tests;

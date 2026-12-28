//! What `hs sys live status|inspect|raw|check` print (`cli_status`, `cli_inspect`, `cli_raw` and `cli_check` of
//! `scripts/live_state.py`): pure over what was read. The lines are a contract with the web interface.

mod check;
mod json;

pub use check::{check, database_down};

use crate::db::live_view::{Delays, Stored, StoredDocument};
use crate::live::rules::clean_to;
use crate::live::topics::Topic;
use std::collections::{BTreeMap, BTreeSet};

/// The most of an error text in a line.
const LINE_ERROR_MAX: usize = 200;

/// Everything the four views are made of.
#[derive(Debug)]
pub struct View<'a> {
    /// The topics: the core table and, after it, the live reads of the extension packages.
    pub topics: &'a [Topic],
    /// The names of the core table.
    pub core: &'a BTreeSet<String>,
    /// What the state database holds.
    pub stored: &'a Stored,
    /// The delay samples.
    pub delays: &'a BTreeMap<String, Delays>,
    /// Now, in seconds of the epoch.
    pub now: f64,
}

/// `collector_alive`: the heartbeat is not older than max(15, 3 x every) seconds.
fn alive(beat: Option<(i64, i64)>, now: f64) -> bool {
    beat.is_some_and(|(time, every)| {
        now - seconds(time) <= seconds(every.saturating_mul(3).max(15))
    })
}

/// A count of seconds as a float, without a cast: the two halves of the number.
fn seconds(value: i64) -> f64 {
    let high = i32::try_from(value >> 32).unwrap_or_default();
    f64::from(high) * 4_294_967_296.0
        + f64::from(u32::try_from(value & 0xffff_ffff).unwrap_or_default())
}

/// `int()` of python: toward zero.
fn whole(value: f64) -> i64 {
    whole_seconds(value)
}

/// The whole seconds of `value`, toward zero.
pub fn whole_seconds(value: f64) -> i64 {
    format!("{:.0}", value.trunc()).parse().unwrap_or_default()
}

fn failed(document: &StoredDocument) -> bool {
    document.err.as_deref().is_some_and(|text| !text.is_empty())
        && document.failed_at.unwrap_or(0) > document.updated
}

/// `_ttl`: the document's own, else the topic's, else 3 x interval.
fn lifetime(document: Option<&StoredDocument>, topic: &Topic) -> u64 {
    document
        .and_then(|document| document.ttl)
        .and_then(|ttl| u64::try_from(ttl).ok())
        .filter(|ttl| *ttl > 0)
        .or(topic.ttl)
        .unwrap_or_else(|| topic.interval.saturating_mul(3))
}

/// `status_of` of a document that is there: fresh, stale, error or expired.
fn status(document: &StoredDocument, ttl: u64, now: f64) -> &'static str {
    if document.updated == 0 {
        return "error";
    }
    let inside = now - seconds(document.updated) <= seconds(i64::try_from(ttl).unwrap_or(i64::MAX));
    match (failed(document), inside) {
        (true, true) => "stale",
        (true, false) => "error",
        (false, true) => "fresh",
        (false, false) => "expired",
    }
}

impl View<'_> {
    /// `checked_doc`: while the collector runs, an unchanged answer was confirmed at its last beat.
    fn checked(&self, name: &str) -> Option<StoredDocument> {
        let mut document = self.stored.documents.get(name)?.clone();
        if let Some((time, _)) = self.stored.beat
            && document.updated != 0
            && alive(self.stored.beat, self.now)
            && !failed(&document)
        {
            document.updated = document.updated.max(time);
        }
        Some(document)
    }

    fn age(&self, document: &StoredDocument) -> Option<i64> {
        (document.updated != 0).then(|| whole(self.now - seconds(document.updated)))
    }

    /// One line of `status` for each topic: 14 columns, `-` for none.
    pub fn status(&self) -> String {
        let beat = self.stored.beat.map_or_else(
            || "-".to_string(),
            |(time, _)| whole(self.now - seconds(time)).max(0).to_string(),
        );
        let mut out = String::new();
        for topic in self.topics {
            out.push_str(&self.status_line(topic, &beat));
            out.push('\n');
        }
        out
    }

    fn status_line(&self, topic: &Topic, beat: &str) -> String {
        let document = self.checked(&topic.name);
        let found = document.as_ref();
        let delay = self.delays.get(&topic.name);
        let millis = |value: Option<i64>| value.map_or_else(|| "-".to_string(), |n| n.to_string());
        let error = found
            .and_then(|held| held.err.as_deref())
            .filter(|text| !text.is_empty())
            .unwrap_or("-");
        [
            topic.name.clone(),
            topic.interval.to_string(),
            found
                .and_then(|held| self.age(held))
                .unwrap_or(-1)
                .to_string(),
            found.map_or(0, |held| held.generation).to_string(),
            millis(found.and_then(|held| held.rc)),
            clean_to(error, LINE_ERROR_MAX),
            millis(found.and_then(|held| held.failed_at).filter(|at| *at != 0)),
            if topic.needs.is_empty() {
                "-".to_string()
            } else {
                topic.needs.join(",")
            },
            found
                .map_or("-", |held| status(held, lifetime(found, topic), self.now))
                .to_string(),
            beat.to_string(),
            millis(delay.and_then(|held| held.collector[0])),
            millis(delay.and_then(|held| held.collector[1])),
            millis(delay.and_then(|held| held.browser[0])),
            millis(delay.and_then(|held| held.browser[1])),
        ]
        .join("\t")
    }
}

#[cfg(test)]
mod tests;

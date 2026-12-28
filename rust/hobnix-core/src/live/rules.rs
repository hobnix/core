//! The decisions of the collector, as pure functions of what the caller measured (hobnix/core#1341 step 5b): what a finished read writes,
//! how long a topic waits for its next read, and which topics a refresh wakes. They are `_store`, `gap`, `pace`, `wait_for`, `stretch` and
//! `refresh` of `scripts/live-collect.py`. No clock, no process and no database is touched here; the actor of `hobnixd` supplies the numbers.

use super::topics::Topic;
use crate::db::live_store::Document;
use std::collections::BTreeSet;

/// The longest failure text kept (`clean` of `scripts/live_state.py`).
const TEXT_LIMIT: usize = 200;

/// One line of printable text: a character that is not printable (a newline, a tab, an escape) becomes a space, then the text is cut.
/// What a package printed must never shape a line of a check.
pub fn clean(text: &str) -> String {
    clean_to(text, TEXT_LIMIT)
}

/// [`clean`] with a cut of its own.
pub fn clean_to(text: &str, limit: usize) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(limit)
        .collect()
}

/// What a finished read writes to the table `live`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    /// The same output as before: nothing is written.
    Nothing,
    /// A document with a new generation.
    Put,
    /// A failure; the document keeps its output.
    Fail(String),
}

/// An event of the log that a read causes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A topic reads again after a failure (`live.collector-recovered`).
    Recovered,
    /// A topic failed after it had worked (`live.collector-failed`).
    Failed {
        /// The exit code of the read.
        rc: i64,
        /// The one line that told why.
        text: String,
    },
}

/// The result of one read, as `_store` decides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// What goes to the database.
    pub write: Write,
    /// What goes to the event log.
    pub events: Vec<Event>,
    /// Whether the topic now counts as failing (it is read at its interval, also while nobody watches).
    pub failing: bool,
}

/// What a read of exit code `rc` that printed `out` and `err` changes, given the document that was there (`old`).
pub fn verdict(old: Option<&Document>, rc: i64, out: &str, err: &str) -> Verdict {
    let mut events = Vec::new();
    if rc == 0 || !out.is_empty() {
        if old.is_some_and(|doc| doc.err.is_some()) {
            events.push(Event::Recovered);
        }
        let same = old.is_some_and(|doc| doc.rc == rc && doc.payload == out && doc.err.is_none());
        let write = if same { Write::Nothing } else { Write::Put };
        return Verdict {
            write,
            events,
            failing: false,
        };
    }
    let text = clean(if err.is_empty() { "no output" } else { err });
    let known = old.is_some_and(|doc| doc.rc == rc && doc.err.as_deref() == Some(text.as_str()));
    if known {
        return Verdict {
            write: Write::Nothing,
            events,
            failing: true,
        };
    }
    if old.is_none_or(|doc| doc.err.is_none()) {
        events.push(Event::Failed {
            rc,
            text: text.clone(),
        });
    }
    Verdict {
        write: Write::Fail(text),
        events,
        failing: true,
    }
}

/// The numbers that stretch and space the reads (`HS_LIVE_*` of the collector).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pacing {
    /// A read that took N seconds is not repeated for N x duty seconds.
    pub duty: f64,
    /// Reads may keep this many cores busy before the timed intervals stretch.
    pub budget: f64,
    /// A topic is not read again sooner than this after its last read, when a refresh woke it.
    pub min_gap: f64,
    /// The same when only the group `any` woke it.
    pub any_gap: f64,
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            duty: 10.0,
            budget: 0.5,
            min_gap: 5.0,
            any_gap: 15.0,
        }
    }
}

/// A number of seconds or milliseconds as a float; one above `u32::MAX` (136 years of seconds) counts as `u32::MAX`.
fn as_float(number: u64) -> f64 {
    f64::from(u32::try_from(number).unwrap_or(u32::MAX))
}

/// The most the timed intervals stretch.
const MAX_STRETCH: f64 = 10.0;

impl Pacing {
    /// The factor on the timed intervals: 1 while the reads (`load` is busy cores over the last minute) stay inside the budget.
    pub fn stretch(&self, load: f64) -> f64 {
        (load / self.budget).clamp(1.0, MAX_STRETCH)
    }

    /// Seconds a topic is left alone after a read: `base`, or duty x the time its last read took when that is longer.
    pub fn gap(&self, took_ms: u64, base: f64) -> f64 {
        let took = as_float(took_ms) / 1000.0;
        base.max(self.duty * took)
    }
}

/// What the caller knows about one topic when it asks how long to wait.
#[derive(Debug, Clone, Copy)]
pub struct Standing {
    /// An open page of the web server wants the topic (a lease that has not run out).
    pub leased: bool,
    /// The last read failed.
    pub failing: bool,
    /// Milliseconds the last read took.
    pub took_ms: u64,
    /// Busy cores over the last minute.
    pub load: f64,
}

impl Pacing {
    /// Seconds between two reads of a topic: its interval, or its idle interval while nobody wants it (a failing topic keeps its interval).
    pub fn pace(topic: &Topic, standing: Standing) -> u64 {
        match topic.idle {
            Some(idle) if !standing.leased && !standing.failing => idle.max(topic.interval),
            _ => topic.interval,
        }
    }

    /// Seconds until the next timed read: pace x stretch, but the idle interval of a topic nobody watches is the safety net and is never
    /// stretched.
    pub fn wait_for(&self, topic: &Topic, standing: Standing) -> f64 {
        let pace = as_float(Self::pace(topic, standing));
        let resting = topic.idle.is_some() && !standing.leased && !standing.failing;
        let wait = if resting {
            pace
        } else {
            pace * self.stretch(standing.load)
        };
        wait.max(self.gap(standing.took_ms, 0.0))
    }
}

/// What a request to read again names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `*`: every topic.
    All,
    /// One topic by name.
    Topic(String),
    /// `@group`: the topics that list the group, and softly those that list `any`.
    Group(String),
    /// The topics a named event lists.
    Names(BTreeSet<String>),
}

impl Request {
    /// `*`, `@group` or a topic name, as the counters and `hs sys live refresh` word it.
    pub fn parse(word: &str) -> Self {
        match word.strip_prefix('@') {
            _ if word == "*" => Self::All,
            Some(group) => Self::Group(group.to_string()),
            None => Self::Topic(word.to_string()),
        }
    }
}

/// A topic a request wakes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Woken {
    /// The topic.
    pub name: String,
    /// Named (or all): read after `min_gap`. A soft wake (only the group `any`) waits `any_gap`.
    pub hard: bool,
}

/// The topics `request` wakes, in the order of `topics`, and how many a group request passed by because nobody wants them now
/// (`idle_now`: a demand topic with no lease). A named request, a named event and `*` never skip a topic.
pub fn wake(
    request: &Request,
    topics: &[Topic],
    idle_now: impl Fn(&Topic) -> bool,
) -> (Vec<Woken>, usize) {
    let mut woken = Vec::new();
    let mut skipped = 0;
    for topic in topics {
        let hard = match request {
            Request::All => true,
            Request::Topic(name) => *name == topic.name,
            Request::Names(names) => names.contains(&topic.name),
            Request::Group(group) => topic.groups.contains(group),
        };
        let soft = !hard && matches!(request, Request::Group(_)) && topic.groups.contains("any");
        if !(hard || soft) {
            continue;
        }
        if matches!(request, Request::Group(_)) && idle_now(topic) {
            skipped += 1;
            continue;
        }
        woken.push(Woken {
            name: topic.name.clone(),
            hard,
        });
    }
    (woken, skipped)
}

#[cfg(test)]
mod tests;

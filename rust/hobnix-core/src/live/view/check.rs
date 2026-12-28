//! `hs sys live check` (`cli_check` and `slow_notes`): one line of key and text for each problem.

use super::{View, alive, failed, lifetime, seconds, status, whole};
use crate::live::rules::clean_to;
use crate::live::topics::Topic;
use std::collections::BTreeMap;

const DOWN: &str = "the live state collector is not running";
const SEE: &str = "Details: systemctl status hs-live";

/// The problem when the state database cannot be read at all.
pub fn database_down(error: &str) -> String {
    format!("live:down\tthe live state database cannot be read ({error}). {SEE}\n")
}

fn is_on(topic: &Topic, capabilities: &BTreeMap<String, bool>) -> bool {
    topic
        .capability
        .as_ref()
        .is_none_or(|name| capabilities.get(name).copied().unwrap_or(true))
}

/// The lines of the problems; empty when there is none. `capabilities`: whether each named capability is on; `limit`: the seconds of
/// `live-limits.tsv` from which a delay is slow.
pub fn check(view: &View<'_>, capabilities: &BTreeMap<String, bool>, limit: f64) -> String {
    let beat = view.stored.beat;
    if !alive(beat, view.now) {
        return match beat {
            Some((time, _)) => {
                let ago = whole(view.now - seconds(time));
                format!("live:down\t{DOWN} (its last beat was {ago} s ago). {SEE}\n")
            }
            None if !view.stored.documents.is_empty() => {
                format!("live:down\t{DOWN} (it has no beat). {SEE}\n")
            }
            // no beat and no document at all: the collector has not started yet (a fresh install)
            None => String::new(),
        };
    }
    let mut lines = Vec::new();
    for topic in view
        .topics
        .iter()
        .filter(|topic| is_on(topic, capabilities))
    {
        stale(view, topic, &mut lines);
    }
    slow(view, limit, &mut lines);
    lines
        .iter()
        .flat_map(|line| [line.as_str(), "\n"])
        .collect()
}

fn stale(view: &View<'_>, topic: &Topic, lines: &mut Vec<String>) {
    let name = &topic.name;
    // nothing read yet: the collector is still starting
    let Some(document) = view.stored.documents.get(name) else {
        return;
    };
    if document.updated == 0 {
        if let Some(error) = document.err.as_deref().filter(|text| !text.is_empty()) {
            let text = clean_to(error, 200);
            lines.push(format!(
                "live:never:{name}\tlive state '{name}' has never been read: {text}. {SEE}"
            ));
        }
        return;
    }
    let mut ttl = lifetime(Some(document), topic);
    // a topic nobody watches runs at its idle interval, that is no stale topic; a failing one keeps its own ttl
    if let Some(idle) = topic.idle
        && !failed(document)
    {
        ttl = ttl.max(idle.saturating_mul(3));
    }
    let Some(checked) = view.checked(name) else {
        return;
    };
    let state = status(&checked, ttl, view.now);
    if state == "expired" || state == "error" {
        let old = whole(view.now - seconds(document.updated));
        let every = topic.interval;
        lines.push(format!("live:stale:{name}\tlive state '{name}' is {state} ({old} s old, read every {every} s). {SEE}"));
    }
}

/// The topics whose worst of the last samples is over the limit; server and browser samples apart.
fn slow(view: &View<'_>, limit: f64, lines: &mut Vec<String>) {
    for (name, delays) in view.delays {
        if !view.topics.iter().any(|topic| topic.name == *name) {
            continue;
        }
        let kinds = [
            (
                &delays.collector_recent,
                "live:slow:",
                "to a new generation",
            ),
            (
                &delays.browser_recent,
                "live:slowweb:",
                "until a page showed it",
            ),
        ];
        for (samples, key, what) in kinds {
            let worst = samples.iter().max().map_or(0.0, |worst| seconds(*worst));
            if samples.is_empty() || worst <= limit * 1000.0 {
                continue;
            }
            let (count, took) = (samples.len(), worst / 1000.0);
            lines.push(format!("{key}{name}\tlive state '{name}' is slow: the worst of its last {count} changes took {took:.1} s {what} (limit {limit} s). Details: hs sys live status"));
        }
    }
}

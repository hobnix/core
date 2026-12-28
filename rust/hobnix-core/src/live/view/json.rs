//! `inspect` and `raw`: the JSON of `cli_inspect` and `cli_raw`, as `json.dumps(..., sort_keys=True)` writes it.

use super::{LINE_ERROR_MAX, View, lifetime, status, whole};
use crate::db::live_view::{Delays, StoredDocument};
use crate::events::notify::python_json;
use crate::live::rules::clean_to;
use crate::live::topics::{LockMode, Topic};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The most of a document that `raw` shows.
const RAW_MAX: usize = 65536;
/// The most of an error text that `raw` shows.
const RAW_ERROR_MAX: usize = 2000;

/// The keys of an object, sorted.
type Entry = BTreeMap<&'static str, Value>;

impl View<'_> {
    /// The JSON of the inspector page. `capabilities`: whether each named capability is on; `leases`: the demand of the web server.
    pub fn inspect(
        &self,
        capabilities: &BTreeMap<String, bool>,
        leases: &BTreeMap<String, i64>,
    ) -> String {
        let entries: Vec<Value> = self
            .topics
            .iter()
            .map(|topic| self.entry(topic, capabilities, leases))
            .collect();
        let mut all = Entry::new();
        all.insert("now", json!(whole(self.now)));
        all.insert("topics", Value::Array(entries));
        printed(all)
    }

    fn entry(
        &self,
        topic: &Topic,
        capabilities: &BTreeMap<String, bool>,
        leases: &BTreeMap<String, i64>,
    ) -> Value {
        let document = self.checked(&topic.name);
        let found = document.as_ref();
        // python prints the keys sorted
        let mut entry = Entry::new();
        entry.insert("topic", json!(topic.name));
        entry.insert("words", json!(topic.words));
        entry.insert("interval", json!(topic.interval));
        let lock = if topic.lock == LockMode::Skip {
            "skip"
        } else {
            "run"
        };
        entry.insert("lock", json!(lock));
        let origin = if self.core.contains(&topic.name) {
            "core"
        } else {
            "extension"
        };
        entry.insert("origin", json!(origin));
        entry.insert("cap", json!(topic.capability));
        let on = topic
            .capability
            .as_ref()
            .is_none_or(|name| capabilities.get(name).copied().unwrap_or(true));
        entry.insert("cap_on", json!(on));
        entry.insert("groups", json!(topic.groups));
        entry.insert("age", json!(found.and_then(|held| self.age(held))));
        entry.insert("gen", json!(found.map_or(0, |held| held.generation)));
        entry.insert("rc", json!(found.and_then(|held| held.rc)));
        let error = found
            .and_then(|held| held.err.as_deref())
            .filter(|text| !text.is_empty())
            .map(|text| clean_to(text, LINE_ERROR_MAX));
        entry.insert("err", json!(error));
        entry.insert(
            "ts_err",
            json!(found.and_then(|held| held.failed_at).filter(|at| *at != 0)),
        );
        entry.insert("bytes", json!(found.map(|held| held.out.len())));
        demand(topic, leases, &mut entry);
        // the needs of a core topic are not part of its entry, those a package declares are
        if !self.core.contains(&topic.name) && !topic.needs.is_empty() {
            let mut needs = topic.needs.clone();
            needs.sort();
            entry.insert("needs", json!(needs));
        }
        freshness(topic, found, self.now, &mut entry);
        if let Some(delay) = self.delays.get(&topic.name) {
            samples(delay, &mut entry);
        }
        Value::Object(object(entry))
    }

    /// The stored document of `topic` as JSON; None when no topic has that name.
    pub fn raw(&self, topic: &str) -> Option<String> {
        self.topics.iter().find(|each| each.name == topic)?;
        let mut entry = Entry::new();
        entry.insert("topic", json!(topic));
        let document = self.stored.documents.get(topic);
        entry.insert("stored", json!(document.is_some()));
        if let Some(document) = document {
            let mut end = document.out.len().min(RAW_MAX);
            while !document.out.is_char_boundary(end) {
                end -= 1;
            }
            let error = document
                .err
                .as_deref()
                .filter(|text| !text.is_empty())
                .map(|text| clean_to(text, RAW_ERROR_MAX));
            entry.insert("ts", json!(document.updated));
            entry.insert("gen", json!(document.generation));
            entry.insert("rc", json!(document.rc));
            entry.insert("err", json!(error));
            entry.insert("ts_err", json!(document.failed_at));
            entry.insert("bytes", json!(document.out.len()));
            entry.insert("truncated", json!(document.out.len() > RAW_MAX));
            entry.insert("out", json!(document.out.get(..end).unwrap_or_default()));
        }
        Some(printed(entry))
    }
}

/// D14: always, or the idle interval and the lease of an open page.
fn demand(topic: &Topic, leases: &BTreeMap<String, i64>, entry: &mut Entry) {
    match topic.idle {
        Some(idle) => {
            entry.insert("demand", json!(format!("idle:{idle}")));
            entry.insert("idle", json!(idle));
            if let Some(until) = leases.get(&topic.name).or_else(|| leases.get("*")) {
                entry.insert("lease", json!(until));
            }
        }
        None => {
            entry.insert("demand", json!("always"));
        }
    }
}

/// Present only for a topic with a document.
fn freshness(topic: &Topic, found: Option<&StoredDocument>, now: f64, entry: &mut Entry) {
    if let Some(document) = found {
        let ttl = lifetime(found, topic);
        entry.insert("status", json!(status(document, ttl, now)));
        entry.insert("ttl", json!(ttl));
        if let Some(source) = &document.source {
            entry.insert("source", json!(source));
        }
    }
}

/// The delay in milliseconds; a key is only there once a sample exists.
fn samples(delay: &Delays, entry: &mut Entry) {
    let values = [
        ("delay_ms_last", delay.collector[0]),
        ("delay_ms_worst", delay.collector[1]),
        ("delay_ms_n", delay.collector[2]),
        ("delay_web_last", delay.browser[0]),
        ("delay_web_worst", delay.browser[1]),
        ("delay_web_n", delay.browser[2]),
    ];
    for (key, value) in values {
        if let Some(value) = value {
            entry.insert(key, json!(value));
        }
    }
}

/// An object; python prints the keys sorted, as this map keeps them.
fn object(entry: Entry) -> Map<String, Value> {
    entry
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect()
}

fn printed(entry: Entry) -> String {
    format!("{}\n", python_json(&object(entry)))
}

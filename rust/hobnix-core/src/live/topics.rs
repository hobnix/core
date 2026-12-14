//! The topic table `scripts/lib/live-topics.tsv` and the slow reads of `collected-reads.tsv`, as `topics`, `topic_info`, `topic_needs`,
//! `graph` and `reads_intervals` of `scripts/live_state.py` and `scripts/live-collect.py` read them. The reads of extension packages
//! (`ext_live`) are not here: they come with the extension host.

use crate::{Error, Result};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::path::Path;

/// What a topic does while the storage is locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockMode {
    /// The read runs.
    Run,
    /// The read is skipped.
    Skip,
}

/// One row of the topic table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Topic {
    /// The name, the key of its document.
    pub name: String,
    /// The words of the `hs sys` read.
    pub words: Vec<String>,
    /// Seconds between two reads.
    pub interval: u64,
    /// Run or skip while the storage is locked.
    pub lock: LockMode,
    /// The capability that must be on; None = always.
    pub capability: Option<String>,
    /// The change areas whose change wakes the topic.
    pub groups: BTreeSet<String>,
    /// Topics whose new generation re-reads this one.
    pub needs: Vec<String>,
    /// Seconds the document counts as fresh; None = 3 x interval.
    pub ttl: Option<u64>,
    /// Seconds a topic with no lease may rest (`idle:<seconds>`); None = always read.
    pub idle: Option<u64>,
}

/// The rows of the table in `text`. Empty lines and lines that start with `#` are skipped, as are lines of fewer than three columns.
///
/// # Errors
/// `Failed` for an interval that is no whole number (the Python reader stops there too).
pub fn parse(text: &str) -> Result<Vec<Topic>> {
    let mut rows = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let columns: Vec<&str> = line.split('\t').collect();
        if columns.len() < 3 {
            continue;
        }
        let name = column(&columns, 0);
        let cell = column(&columns, 2);
        let interval = cell.trim().parse::<u64>().map_err(|error| {
            Error::failed(format!(
                "live-topics: topic {name} has the interval \"{cell}\""
            ))
            .because(error)
        })?;
        rows.push(row(&columns, interval));
    }
    Ok(rows)
}

fn column<'a>(columns: &[&'a str], index: usize) -> &'a str {
    columns.get(index).copied().unwrap_or("")
}

fn list(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty() && *part != "-")
        .map(str::to_string)
}

/// A positive whole number of seconds; anything else is None.
fn seconds(text: &str) -> Option<u64> {
    text.parse::<u64>().ok().filter(|n| *n > 0)
}

fn row(columns: &[&str], interval: u64) -> Topic {
    let capability = column(columns, 4);
    let idle = column(columns, 8)
        .trim()
        .strip_prefix("idle:")
        .and_then(|n| {
            if n.bytes().all(|byte| byte.is_ascii_digit()) {
                seconds(n)
            } else {
                None
            }
        });
    Topic {
        name: column(columns, 0).to_string(),
        words: column(columns, 1)
            .split_whitespace()
            .map(str::to_string)
            .collect(),
        interval,
        lock: if column(columns, 3) == "skip" {
            LockMode::Skip
        } else {
            LockMode::Run
        },
        capability: (!capability.is_empty() && capability != "-").then(|| capability.to_string()),
        groups: list(column(columns, 5)).collect(),
        needs: list(column(columns, 6)).collect(),
        ttl: seconds(column(columns, 7)),
        idle,
    }
}

/// The named events of `event-topics.tsv` (`event_topics` of `live_state.py`): the kind of an event to the topics or `@groups` it refreshes.
/// Lines that are empty, comments, or have no second column are skipped; a `-` in the list is no topic.
pub fn parse_event_topics(text: &str) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let columns: Vec<&str> = line.split('\t').collect();
        let kind = column(&columns, 0);
        if kind.is_empty() || kind.starts_with('#') || columns.len() < 2 {
            continue;
        }
        out.insert(kind.to_string(), list(column(&columns, 1)).collect());
    }
    out
}

/// The named events of the file `path`; none when it cannot be read, as `event_topics` has it.
pub fn load_event_topics(path: &Path) -> BTreeMap<String, Vec<String>> {
    std::fs::read_to_string(path).map_or_else(|_| BTreeMap::new(), |text| parse_event_topics(&text))
}

/// The topics of the two files: `topics_file` parsed, then the intervals of `collected_file` applied (a missing `collected_file` changes nothing,
/// as `reads_intervals` has it).
///
/// # Errors
/// `Failed` when `topics_file` cannot be read or has a row with no interval.
pub fn load(topics_file: &Path, collected_file: &Path) -> Result<Vec<Topic>> {
    let text = std::fs::read_to_string(topics_file).map_err(|error| {
        Error::failed(format!("live-topics: {}: {error}", topics_file.display())).because(error)
    })?;
    let mut topics = parse(&text)?;
    if let Ok(reads) = std::fs::read_to_string(collected_file) {
        apply_collected_reads(&mut topics, &reads);
    }
    Ok(topics)
}

/// `reads_intervals`: a topic is read at least as often as `collected-reads.tsv` says for its words, and never less often than its own row.
/// Lines that are not `words<TAB>seconds` with seconds above 0 are skipped.
pub fn apply_collected_reads(topics: &mut [Topic], text: &str) {
    let mut every: BTreeMap<Vec<String>, u64> = BTreeMap::new();
    for line in text.lines() {
        let columns: Vec<&str> = line.split('\t').collect();
        let first = column(&columns, 0);
        if first.trim().is_empty() || first.starts_with('#') || columns.len() < 2 {
            continue;
        }
        let Some(secs) = seconds(column(&columns, 1).trim()) else {
            continue;
        };
        let words = first.split_whitespace().map(str::to_string).collect();
        every.insert(words, secs);
    }
    for topic in topics {
        if let Some(secs) = every.get(&topic.words) {
            topic.interval = topic.interval.min(*secs);
        }
    }
}

/// The order of the reads and their needs, cleaned (`graph`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graph {
    /// Every topic after those it needs; ties by name.
    pub order: Vec<String>,
    /// The needs without unknown targets, self references and cycles.
    pub needs: BTreeMap<String, Vec<String>>,
    /// The text of each problem.
    pub problems: Vec<String>,
}

/// The needs of each topic without unknown targets and self references; each one dropped is a problem.
fn clean_needs(topics: &[Topic], problems: &mut Vec<String>) -> BTreeMap<String, Vec<String>> {
    let known: BTreeSet<&str> = topics.iter().map(|topic| topic.name.as_str()).collect();
    let mut by_name: Vec<&Topic> = topics.iter().collect();
    by_name.sort_by(|left, right| left.name.cmp(&right.name));
    let mut clean = BTreeMap::new();
    for topic in by_name {
        let mut keep = BTreeSet::new();
        for need in &topic.needs {
            if *need == topic.name {
                problems.push(format!("topic {} needs itself", topic.name));
            } else if !known.contains(need.as_str()) {
                problems.push(format!("topic {} needs unknown topic {need}", topic.name));
            } else {
                keep.insert(need.clone());
            }
        }
        clean.insert(topic.name.clone(), keep.into_iter().collect());
    }
    clean
}

/// The topics of `clean` in dependency order (ties by name); the topics of a cycle are left out.
fn sorted(clean: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut users: BTreeMap<&str, Vec<&str>> = clean
        .keys()
        .map(|name| (name.as_str(), Vec::new()))
        .collect();
    let mut left: BTreeMap<&str, usize> = BTreeMap::new();
    for (name, needs) in clean {
        left.insert(name.as_str(), needs.len());
        for need in needs {
            if let Some(list) = users.get_mut(need.as_str()) {
                list.push(name.as_str());
            }
        }
    }
    let mut heap: BinaryHeap<Reverse<&str>> = left
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(name, _)| Reverse(*name))
        .collect();
    let mut order: Vec<String> = Vec::new();
    while let Some(Reverse(name)) = heap.pop() {
        order.push(name.to_string());
        for user in users.get(name).cloned().unwrap_or_default() {
            if let Some(count) = left.get_mut(user) {
                *count -= 1;
                if *count == 0 {
                    heap.push(Reverse(user));
                }
            }
        }
    }
    order
}

/// The dependency graph of `topics`. A topic that needs itself or an unknown topic loses that need and is a problem; the topics of a
/// cycle lose all their needs, come last, and are a problem.
pub fn graph(topics: &[Topic]) -> Graph {
    let mut problems = Vec::new();
    let mut clean = clean_needs(topics, &mut problems);
    let mut order = sorted(&clean);
    let placed: BTreeSet<String> = order.iter().cloned().collect();
    let stuck: Vec<String> = clean
        .keys()
        .filter(|name| !placed.contains(*name))
        .cloned()
        .collect();
    if !stuck.is_empty() {
        problems.push(format!("dependency cycle among: {}", stuck.join(", ")));
        for name in &stuck {
            clean.insert(name.clone(), Vec::new());
        }
        order.extend(stuck);
    }
    Graph {
        order,
        needs: clean,
        problems,
    }
}

#[cfg(test)]
mod tests;

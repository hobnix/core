//! The live topics of extension packages: their declared live reads, and the snapshots that their services write (`ext_live_rows` and
//! `ext_snapshots` of `scripts/hs_ext.py`, `rescan` and `SnapshotWatch` of `scripts/live-collect.py`). The declarations are checked by
//! `hs_ext.py collector-list`, which stays the one rule for them; here its answer is read, and the snapshot files.

use super::topics::{LockMode, Topic};
use crate::{Error, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// The longest name of a topic or of its file.
const NAME_MAX: usize = 100;

#[derive(Deserialize)]
struct Listing {
    topics: Vec<Row>,
    snapshots: BTreeMap<String, PathBuf>,
    problems: Vec<String>,
}

#[derive(Deserialize)]
struct Row {
    name: String,
    words: Vec<String>,
    interval: u64,
    locked: String,
    cap: Option<String>,
    idle: u64,
    needs: Vec<String>,
}

/// What the packages that are on give the collector.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extensions {
    /// The live reads, one topic each; every name starts with `ext-`.
    pub topics: Vec<Topic>,
    /// The folder of the snapshot files of each package that is on.
    pub snapshots: BTreeMap<String, PathBuf>,
    /// The declarations that were switched off, each with its reason.
    pub problems: Vec<String>,
}

/// Reads the answer of `hs_ext.py collector-list`.
///
/// # Errors
/// `Failed` when `text` is not that answer.
pub fn parse(text: &str) -> Result<Extensions> {
    let listing: Listing = serde_json::from_str(text).map_err(|error| {
        Error::failed("the list of the extension packages cannot be read").because(error)
    })?;
    let topics = listing
        .topics
        .into_iter()
        .filter(|row| row.name.starts_with("ext-"))
        .map(|row| Topic {
            groups: BTreeSet::from([group_of(&row.words)]),
            name: row.name,
            words: row.words,
            interval: row.interval,
            lock: if row.locked == "skip" {
                LockMode::Skip
            } else {
                LockMode::Run
            },
            capability: row.cap,
            needs: row.needs,
            ttl: None,
            idle: Some(row.idle),
        })
        .collect();
    Ok(Extensions {
        topics,
        snapshots: listing.snapshots,
        problems: listing.problems,
    })
}

/// The change area of a package, from the words `ext <package> ...` of its read.
fn group_of(words: &[String]) -> String {
    format!("ext-{}", words.get(1).map_or("", String::as_str))
}

/// `TOPIC_NAME`: `[a-z0-9][a-z0-9-]{0,99}`.
fn is_name(name: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    name.len() <= NAME_MAX
        && name.bytes().next().is_some_and(plain)
        && name.bytes().all(|byte| plain(byte) || byte == b'-')
}

/// The snapshots that are there now: the topic `ext-<name>-<file>` and the text of each `<file>.json`, by package and file name. A folder
/// or file that cannot be read gives none.
pub fn snapshots(folders: &BTreeMap<String, PathBuf>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, folder) in folders {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        let mut files: Vec<String> = entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .collect();
        files.sort();
        for file in files {
            let Some(stem) = file.strip_suffix(".json") else {
                continue;
            };
            let topic = format!("ext-{name}-{stem}");
            if !is_name(stem) || topic.len() > NAME_MAX {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(folder.join(&file)) {
                out.push((topic, text));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;

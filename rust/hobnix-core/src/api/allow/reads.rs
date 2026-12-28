//! The reads `GET /api/sys/<words>` may run: `READS` of scripts/web-serve.py, one line of reads.jsonl per entry.

use super::pattern::Pattern;
use crate::api::Tier;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The entries of the core, in the order of scripts/web-serve.py.
const CORE: &str = include_str!("reads.jsonl");

/// What a read answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Tab-separated rows.
    Tsv,
    /// One JSON document.
    Json,
    /// Plain text.
    Text,
}

/// A line of reads.jsonl.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadRow {
    words: Vec<String>,
    kind: Kind,
    tier: Tier,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    query: Vec<QueryRow>,
    #[serde(default)]
    topic: Option<Topic>,
    ttl: u64,
    #[serde(default)]
    nocache: bool,
    #[serde(default)]
    ondemand: bool,
}

/// How long the answer of a read is kept (`ttl`, `nocache`, `ondemand` of an entry of `READS`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cache {
    /// Seconds an answer is fresh; 0 = never kept nor warmed.
    pub ttl: u64,
    /// The answer is never kept (it may hold a secret).
    pub nocache: bool,
    /// Only a page that shows it makes it run: no warm-up, and no answer older than the ttl is given.
    pub ondemand: bool,
}

/// The live-state topic a read is served from (`topic` of an entry of `READS`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Topic {
    /// One topic: `/api/sys/<words>` follows it.
    Name(String),
    /// A topic for each pool: `<kind>-<word>-<pool>`; `/api/sys/<words>?pool=<pool>` follows it.
    Pool(String, String),
}

/// A read of the core with its live topic, for the session answer (`features.topics`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreTopic {
    /// The words after `hs sys`.
    pub words: Vec<String>,
    /// The topic of the read.
    pub topic: Topic,
}

/// The core reads that have a live topic, in the order of reads.jsonl.
///
/// # Errors
/// `Failed` when a line of reads.jsonl is not an entry.
pub fn core_topics() -> Result<Vec<CoreTopic>> {
    let mut out = Vec::new();
    for line in CORE.lines() {
        let row: ReadRow = serde_json::from_str(line)
            .map_err(|error| Error::failed(format!("reads.jsonl: {error}")))?;
        if let Some(topic) = row.topic {
            out.push(CoreTopic {
                words: row.words,
                topic,
            });
        }
    }
    Ok(out)
}

/// A read of the core as the published document lists it (ADR 0039 rule 15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreRead {
    /// The words after `hs sys`.
    pub words: Vec<String>,
    /// What it answers.
    pub kind: Kind,
    /// Whether its shape is a promise.
    pub tier: Tier,
    /// How many path segments follow the words.
    pub args: usize,
    /// The names of its query values with their flags (empty: the value alone), in the order of reads.jsonl.
    pub query: Vec<(String, String)>,
    /// Seconds an answer is fresh.
    pub ttl: u64,
}

/// The core reads, in the order of reads.jsonl.
///
/// # Errors
/// `Failed` when a line of reads.jsonl is not an entry.
pub fn core_reads() -> Result<Vec<CoreRead>> {
    CORE.lines()
        .map(|line| {
            let row: ReadRow = serde_json::from_str(line)
                .map_err(|error| Error::failed(format!("reads.jsonl: {error}")))?;
            Ok(CoreRead {
                words: row.words,
                kind: row.kind,
                tier: row.tier,
                args: row.args.len(),
                query: row
                    .query
                    .into_iter()
                    .map(|value| (value.name, value.flag))
                    .collect(),
                ttl: row.ttl,
            })
        })
        .collect()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryRow {
    name: String,
    pattern: String,
    flag: String,
}

/// One value of the query string a read takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// The name in the query string.
    pub name: String,
    /// What the value must match.
    pub pattern: Pattern,
    /// The flag put before the value on the command line; None: the value alone.
    pub flag: Option<String>,
}

/// One read: the words of its `hs sys` row, its arguments (path segments after the words) and its query values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// The words after `hs sys`.
    pub words: Vec<String>,
    /// What it answers.
    pub kind: Kind,
    /// Whether its shape is a promise (ADR 0039 rules 1 and 2).
    pub tier: Tier,
    /// One pattern per argument; the path has exactly these.
    pub args: Vec<Pattern>,
    /// The query values it takes, sorted by name (the order they go on the command line).
    pub query: Vec<Query>,
    /// How long its answer is kept.
    pub cache: Cache,
    /// The live topic when it is served from the state database.
    pub topic: Option<Topic>,
}

impl Read {
    /// The same with its cache settings.
    #[must_use]
    pub fn with_cache(mut self, cache: Cache) -> Read {
        self.cache = cache;
        self
    }

    /// A read from its parts; the query is sorted by name.
    pub fn new(
        words: Vec<String>,
        kind: Kind,
        tier: Tier,
        args: Vec<Pattern>,
        mut query: Vec<Query>,
    ) -> Read {
        query.sort_by(|left, right| left.name.cmp(&right.name));
        Read {
            words,
            kind,
            tier,
            args,
            query,
            cache: Cache::default(),
            topic: None,
        }
    }
}

/// The list of reads, looked up by the longest words a path starts with.
#[derive(Debug, Clone)]
pub struct Reads {
    entries: Vec<Read>,
}

impl Reads {
    /// The reads of the core.
    ///
    /// # Errors
    /// `Failed` when a line of reads.jsonl is not an entry or holds a pattern that does not compile (a test reads them all).
    pub fn core() -> Result<Reads> {
        let mut entries = Vec::new();
        for line in CORE.lines() {
            let row: ReadRow = serde_json::from_str(line)
                .map_err(|error| Error::failed(format!("reads.jsonl: {error}")))?;
            let args = row
                .args
                .iter()
                .map(|text| Pattern::new(text))
                .collect::<Result<Vec<_>>>()?;
            let mut query = Vec::new();
            for value in row.query {
                let flag = (!value.flag.is_empty()).then_some(value.flag);
                query.push(Query {
                    name: value.name,
                    pattern: Pattern::new(&value.pattern)?,
                    flag,
                });
            }
            let cache = Cache {
                ttl: row.ttl,
                nocache: row.nocache,
                ondemand: row.ondemand,
            };
            let mut read = Read::new(row.words, row.kind, row.tier, args, query).with_cache(cache);
            read.topic = row.topic;
            entries.push(read);
        }
        Ok(Reads { entries })
    }

    /// Every read, in the order they were added.
    pub fn entries(&self) -> &[Read] {
        &self.entries
    }

    /// Add `read`; one with the same words is replaced (a package read that is loaded again).
    pub fn insert(&mut self, read: Read) {
        match self
            .entries
            .iter_mut()
            .find(|known| known.words == read.words)
        {
            Some(known) => *known = read,
            None => self.entries.push(read),
        }
    }

    /// Remove the reads whose first two words are `ext <package>`.
    pub fn remove_package(&mut self, package: &str) {
        self.entries.retain(|read| {
            !(read.words.first().is_some_and(|word| word == "ext")
                && read.words.get(1).is_some_and(|word| word == package))
        });
    }

    /// The read a path asks for and the words of its command line, as `Reads.resolve` of scripts/web-serve.py: the longest words the
    /// segments start with; the rest are exactly its arguments; each query value it takes and `query` names (the first one of that
    /// name) is checked and put after them. None when no read fits, or the read that fits refuses an argument or a value.
    pub fn resolve(
        &self,
        segments: &[&str],
        query: &[(&str, &str)],
    ) -> Option<(&Read, Vec<String>)> {
        let read = (1..=segments.len()).rev().find_map(|length| {
            let words = segments.get(..length)?;
            self.entries.iter().find(|read| {
                read.words
                    .iter()
                    .map(String::as_str)
                    .eq(words.iter().copied())
            })
        })?;
        let extra = segments.get(read.words.len()..)?;
        if extra.len() != read.args.len()
            || !read
                .args
                .iter()
                .zip(extra)
                .all(|(pattern, value)| pattern.is_match(value))
        {
            return None;
        }
        let mut argv: Vec<String> = segments
            .iter()
            .map(|segment| (*segment).to_string())
            .collect();
        for wanted in &read.query {
            let Some((_, value)) = query.iter().find(|(name, _)| *name == wanted.name) else {
                continue;
            };
            if !wanted.pattern.is_match(value) {
                return None;
            }
            argv.extend(wanted.flag.iter().cloned());
            argv.push((*value).to_string());
        }
        Some((read, argv))
    }
}

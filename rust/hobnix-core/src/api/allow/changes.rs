//! The changes `POST /api/plan` and `POST /api/start` may run: `CHANGES` of scripts/web-serve.py, one line of changes.jsonl per area.
//! Per area a closed list of argument shapes; the change script checks everything again at start.

use super::pattern::Pattern;
use crate::api::Tier;
use crate::{Error, Result};
use serde::Deserialize;

/// The areas of the core, in the order of scripts/web-serve.py.
const CORE: &str = include_str!("changes.jsonl");

/// A line of changes.jsonl.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AreaRow {
    area: String,
    tier: Tier,
    entries: Vec<EntryRow>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum EntryRow {
    Exact(Vec<String>),
    Options(OptionsRow),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionsRow {
    fixed: Vec<String>,
    #[serde(default)]
    opts: Vec<OptionRow>,
    #[serde(default)]
    need: Vec<String>,
    #[serde(default)]
    stdin: bool,
    #[serde(default)]
    selection: bool,
    #[serde(default)]
    document: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionRow {
    flag: String,
    pattern: Option<String>,
    repeats: bool,
}

/// An option of a shape with options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opt {
    /// The flag, `--name`.
    pub flag: String,
    /// What its value must match; None: a switch without a value.
    pub pattern: Option<Pattern>,
    /// Whether it may be given more than once.
    pub repeats: bool,
}

/// Fixed arguments, then options in any order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The first arguments, one pattern each.
    pub fixed: Vec<Pattern>,
    /// The options that may follow.
    pub opts: Vec<Opt>,
    /// Flags that must be there.
    pub need: Vec<String>,
    /// Takes one line on stdin (a password, an answer).
    pub stdin: bool,
    /// Takes the file manager's selection on stdin.
    pub selection: bool,
    /// Takes a docker app document on stdin.
    pub document: bool,
}

/// One allowed shape of the arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// Exactly these arguments, one pattern each.
    Exact(Vec<Pattern>),
    /// Fixed arguments and options.
    Options(Options),
}

impl Entry {
    /// Whether `args` have this shape, as `_entry_match` of scripts/web-serve.py.
    pub fn matches(&self, args: &[&str]) -> bool {
        let all_match = |patterns: &[Pattern], values: &[&str]| {
            patterns
                .iter()
                .zip(values)
                .all(|(pattern, value)| pattern.is_match(value))
        };
        let options = match self {
            Entry::Exact(patterns) => {
                return args.len() == patterns.len() && all_match(patterns, args);
            }
            Entry::Options(options) => options,
        };
        let Some(rest) = args.get(options.fixed.len()..) else {
            return false;
        };
        if !all_match(&options.fixed, args) {
            return false;
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut words = rest.iter();
        while let Some(flag) = words.next() {
            let Some(opt) = options.opts.iter().find(|opt| opt.flag == *flag) else {
                return false;
            };
            if seen.contains(flag) && !opt.repeats {
                return false;
            }
            seen.push(flag);
            if let Some(pattern) = &opt.pattern
                && !words.next().is_some_and(|value| pattern.is_match(value))
            {
                return false;
            }
        }
        options
            .need
            .iter()
            .all(|flag| seen.contains(&flag.as_str()))
    }

    fn takes(&self, what: fn(&Options) -> bool) -> bool {
        match self {
            Entry::Exact(_) => false,
            Entry::Options(options) => what(options),
        }
    }
}

/// The shapes of one area.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Area {
    /// The area: the word after `hs sys`, or `ext/<package>`.
    pub name: String,
    /// Whether its shape is a promise (ADR 0039 rules 1 and 2).
    pub tier: Tier,
    /// The allowed shapes.
    pub entries: Vec<Entry>,
}

/// What the shapes that fit a change take on stdin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hit {
    /// One line.
    pub stdin: bool,
    /// The file manager's selection.
    pub selection: bool,
    /// A docker app document.
    pub document: bool,
}

/// The list of areas.
#[derive(Debug, Clone)]
pub struct Changes {
    areas: Vec<Area>,
}

impl Changes {
    /// The areas of the core.
    ///
    /// # Errors
    /// `Failed` when a line of changes.jsonl is not an area or holds a pattern that does not compile (a test reads them all).
    pub fn core() -> Result<Changes> {
        let mut areas = Vec::new();
        for line in CORE.lines() {
            let row: AreaRow = serde_json::from_str(line)
                .map_err(|error| Error::failed(format!("changes.jsonl: {error}")))?;
            let entries = row
                .entries
                .into_iter()
                .map(entry)
                .collect::<Result<Vec<_>>>()?;
            areas.push(Area {
                name: row.area,
                tier: row.tier,
                entries,
            });
        }
        Ok(Changes { areas })
    }

    /// Every area, in the order they were added.
    pub fn areas(&self) -> &[Area] {
        &self.areas
    }

    /// Add `area`; one of the same name is replaced.
    pub fn insert(&mut self, area: Area) {
        match self.areas.iter_mut().find(|known| known.name == area.name) {
            Some(known) => *known = area,
            None => self.areas.push(area),
        }
    }

    /// Remove the area of a name.
    pub fn remove(&mut self, name: &str) {
        self.areas.retain(|area| area.name != name);
    }

    /// Whether `args` fit a shape of `area`, and what the shapes that fit take; None when no shape fits.
    pub fn check(&self, area: &str, args: &[&str]) -> Option<Hit> {
        let area = self.areas.iter().find(|known| known.name == area)?;
        let hits: Vec<&Entry> = area
            .entries
            .iter()
            .filter(|entry| entry.matches(args))
            .collect();
        if hits.is_empty() {
            return None;
        }
        let any = |what: fn(&Options) -> bool| hits.iter().any(|entry| entry.takes(what));
        Some(Hit {
            stdin: any(|options| options.stdin),
            selection: any(|options| options.selection),
            document: any(|options| options.document),
        })
    }
}

/// An entry of changes.jsonl with its patterns compiled.
fn entry(row: EntryRow) -> Result<Entry> {
    let compile = |texts: &[String]| {
        texts
            .iter()
            .map(|text| Pattern::new(text))
            .collect::<Result<Vec<_>>>()
    };
    Ok(match row {
        EntryRow::Exact(patterns) => Entry::Exact(compile(&patterns)?),
        EntryRow::Options(row) => {
            let mut opts = Vec::new();
            for opt in row.opts {
                let pattern = opt.pattern.as_deref().map(Pattern::new).transpose()?;
                opts.push(Opt {
                    flag: opt.flag,
                    pattern,
                    repeats: opt.repeats,
                });
            }
            Entry::Options(Options {
                fixed: compile(&row.fixed)?,
                opts,
                need: row.need,
                stdin: row.stdin,
                selection: row.selection,
                document: row.document,
            })
        }
    })
}

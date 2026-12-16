//! `changes list`: what changed in Hobnix since the last update, from the entries of `docs/changelog`. The lines are those of `hs sys changes
//! list` (`--list` of scripts/changes.sh with `rows` of scripts/lib/changelog.py), byte for byte (tests/changes-rust.sh compares them).

mod entry;
#[cfg(test)]
mod tests;

use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::{Changelog, Host, Revision};
use crate::{Error, Result};
use entry::{Entry, parse, row};
use serde::{Deserialize, Serialize};

/// The operation `changes list`.
pub(crate) struct ChangesList;

/// What to list.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChangesInput {
    /// The entries from this day on, `YYYY-MM-DD`.
    #[serde(default)]
    pub(crate) since: Option<String>,
    /// The entries added since this commit (7 to 40 hexadecimal characters).
    #[serde(default)]
    pub(crate) from: Option<String>,
    /// Every entry.
    #[serde(default)]
    pub(crate) all: bool,
    /// Only how many entries that is.
    #[serde(default)]
    pub(crate) count: bool,
}

/// The lines, each ended by a newline.
pub(crate) struct ChangeRows(String);

impl SysLines for ChangeRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// What a column holds when there is no value.
const NO_VALUE: &str = "-";
/// The entries shown when there is no base to measure from.
const NEWEST: usize = 10;

impl Read for ChangesList {
    type Input = ChangesInput;
    type Output = ChangeRows;

    const DECLARATION: Declaration = Declaration {
        name: "changes list",
        summary: "What changed since the last update, from the changelog",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "since",
            kind: FieldKind::Text,
            help: "Only the entries from this day on (YYYY-MM-DD)",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "from",
            kind: FieldKind::Text,
            help: "Only the entries added since this commit",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "all",
            kind: FieldKind::Boolean,
            help: "Every entry",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "count",
            kind: FieldKind::Boolean,
            help: "Only how many entries there are",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(_input: &ChangesInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &ChangesInput, host: &Host) -> Result<ChangeRows> {
        if let Some(since) = &input.since
            && !entry::is_real_day(since)
        {
            return Err(Error::refused(format!(
                "'{since}' is not a date. Use YYYY-MM-DD."
            )));
        }
        if let Some(from) = &input.from
            && !is_commit_name(from)
        {
            return Err(Error::refused(format!("'{from}' is not a revision.")));
        }
        let range = select(input, host)?;
        let rows: Vec<String> = range.entries.iter().map(row).collect();
        if input.count {
            return Ok(ChangeRows(format!("{}\n", rows.len())));
        }
        let mut lines = format!("range\t{}\t{}\t{}\n", range.base, range.head, range.mode);
        for row in &rows {
            lines.push_str(row);
            lines.push('\n');
        }
        Ok(ChangeRows(lines))
    }
}

/// The entries and the range they were taken from.
struct Range {
    base: String,
    head: String,
    mode: &'static str,
    entries: Vec<Entry>,
}

fn select(input: &ChangesInput, host: &Host) -> Result<Range> {
    let changelog = host.changelog();
    let head = host
        .git()
        .head_commit()
        .ok()
        .flatten()
        .map_or_else(|| NO_VALUE.to_string(), |commit| commit.to_string());
    if let Some(since) = &input.since {
        return Ok(Range {
            base: since.clone(),
            head,
            mode: "since",
            entries: entries(changelog, &Names::All, Some(since), None)?,
        });
    }
    if input.all {
        return Ok(Range {
            base: NO_VALUE.to_string(),
            head,
            mode: "all",
            entries: entries(changelog, &Names::All, None, None)?,
        });
    }
    since_the_last_update(input, host, head)
}

/// The entries added between the revision before the last update and the running one: the default, and `--from`.
fn since_the_last_update(input: &ChangesInput, host: &Host, head: String) -> Result<Range> {
    let (git, changelog) = (host.git(), host.changelog());
    let (mode, candidate) = match &input.from {
        Some(from) => ("from", Some(from.clone())),
        None => ("update", host.machine().rebuild_stamp("prev")?),
    };
    let is_commit = |name: &Revision| git.commit_of(name).ok().flatten().is_some();
    // the end is the revision the stamp says is running: after a rolled-back update the checkout is ahead of it
    let mut end = head;
    if let Some(running) = host
        .machine()
        .rebuild_stamp("rev")?
        .filter(|stamp| !stamp.is_empty())
        && running != end
        && end != NO_VALUE
        && Revision::parse(&running).is_some_and(|name| is_commit(&name))
    {
        end = running;
    }
    let from_commit = candidate
        .filter(|name| !name.is_empty())
        .and_then(|name| Revision::parse(&name))
        .filter(is_commit);
    let ends = from_commit.zip(Revision::parse(&end).filter(|_| end != NO_VALUE));
    let Some((first, last)) = ends else {
        return Ok(Range {
            base: NO_VALUE.to_string(),
            head: end,
            mode: "newest",
            entries: entries(changelog, &Names::All, None, Some(NEWEST))?,
        });
    };
    let added = git
        .changelog_files_added(&first, &last)
        .ok()
        .flatten()
        .unwrap_or_default();
    Ok(Range {
        base: first.to_string(),
        head: end,
        mode,
        entries: entries(changelog, &Names::Paths(added), None, None)?,
    })
}

/// Which files to read.
enum Names {
    /// Every file of the folder.
    All,
    /// The paths that `git diff --name-only` printed.
    Paths(Vec<String>),
}

/// The valid entries of the files, from `since` on, newest first (date, then id, descending), at most `limit`.
fn entries(
    changelog: &dyn Changelog,
    names: &Names,
    since: Option<&String>,
    limit: Option<usize>,
) -> Result<Vec<Entry>> {
    let files: Vec<String> = match names {
        Names::All => changelog.entry_names()?,
        Names::Paths(paths) => paths
            .iter()
            .map(|path| path.trim_matches(crate::ops::pyformat::is_py_space))
            .filter(|path| {
                path.starts_with("docs/changelog/") && path.strip_suffix(".toml").is_some()
            })
            .filter_map(|path| path.rsplit('/').next().map(str::to_string))
            .collect(),
    };
    let mut found = Vec::new();
    for name in files {
        let Some(text) = changelog.entry_text(&name)? else {
            continue;
        };
        if let Some(entry) = parse(&name, &text, changelog)
            && since.is_none_or(|day| entry.date.as_str() >= day.as_str())
        {
            found.push(entry);
        }
    }
    found.sort_by(|left, right| (&right.date, &right.id).cmp(&(&left.date, &left.id)));
    found.truncate(limit.unwrap_or(usize::MAX));
    Ok(found)
}

/// `^[0-9a-f]{7,40}$`.
fn is_commit_name(text: &str) -> bool {
    (7..=40).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

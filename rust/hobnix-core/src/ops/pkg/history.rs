//! `pkg history`: the versions of one package as the signed index of its repository lists them (`history` of `scripts/pkg_repo.py`, `hs sys
//! pkg history <name>`): `history` TAB `index`|`none`, then one `version` line for the current version and one per older one. The lines are
//! those of the script, byte for byte (tests/pkg-history-rust.sh compares them). Nothing is fetched and no package file is read.

use super::available::{is_truthy, python_text};
use super::market::{Listed, catalog, tsv_row};
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::{Host, first_published, older_versions};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(test)]
mod tests;

/// The operation `pkg history`.
pub(crate) struct PkgHistory;

/// Which package, and of which repository when more than one has it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HistoryInput {
    /// The name of the package.
    pub(crate) name: String,
    /// The repository; empty is as none.
    #[serde(default)]
    pub(crate) repo: Option<String>,
}

/// The lines, each ended by a newline.
pub(crate) struct HistoryRows(String);

impl SysLines for HistoryRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// White space as `str.split()` of Python takes it: that of Unicode and the four separators `\x1c` to `\x1f`.
fn is_space(letter: char) -> bool {
    letter.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&letter)
}

/// A text of the repository on one line, at most 500 characters; `-` for what is no text or empty.
fn one_line(value: Option<&Value>) -> String {
    let joined = value
        .and_then(Value::as_str)
        .map(|text| {
            let words: Vec<&str> = text
                .split(is_space)
                .filter(|word| !word.is_empty())
                .collect();
            words.join(" ").chars().take(500).collect::<String>()
        })
        .unwrap_or_default();
    if joined.is_empty() {
        "-".to_string()
    } else {
        joined
    }
}

/// One `version` line: `row` is an entry or an older row of it, `date` its day when it has one.
fn version_line(
    row: &serde_json::Map<String, Value>,
    date: Option<&str>,
    which: &str,
    changes: Option<&Value>,
) -> String {
    let yanked = is_truthy(row.get("yanked"));
    let reason = if yanked {
        one_line(row.get("yanked_reason"))
    } else {
        "-".to_string()
    };
    tsv_row(&[
        "version",
        &python_text(row.get("version")).unwrap_or_default(),
        date.filter(|day| !day.is_empty()).unwrap_or("-"),
        which,
        if yanked { "yes" } else { "no" },
        &reason,
        &one_line(changes),
    ])
}

fn lines_of(listed: &Listed) -> String {
    let entry = &listed.offer.entry;
    let Some(fields) = entry.as_object().filter(|_| listed.index) else {
        return "history\tnone\n".to_string();
    };
    let changes = entry.get("meta").and_then(|meta| meta.get("changes"));
    let mut lines = "history\tindex\n".to_string();
    lines.push_str(&version_line(
        fields,
        first_published(entry),
        "current",
        changes,
    ));
    for row in older_versions(entry) {
        let date = row.get("date").and_then(Value::as_str);
        lines.push_str(&version_line(row, date, "older", row.get("changes")));
    }
    lines
}

impl Read for PkgHistory {
    type Input = HistoryInput;
    type Output = HistoryRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg history",
        summary: "The versions of a package as its repository lists them",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            kind: FieldKind::Text,
            help: "the package",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "repo",
            kind: FieldKind::Text,
            help: "the repository, when more than one has the package",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(_input: &HistoryInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &HistoryInput, host: &Host) -> Result<HistoryRows> {
        let name = input.name.as_str();
        let repository = input.repo.as_deref().filter(|repo| !repo.is_empty());
        let rows: Vec<Listed> = catalog(host)?
            .into_iter()
            .filter(|(package, listed)| {
                package == name && repository.is_none_or(|repo| listed.repository == repo)
            })
            .map(|(_, listed)| listed)
            .collect();
        match rows.as_slice() {
            [] => Err(Error::refused(format!(
                "no package {name} in the repositories (hs pkg fetch updates them)"
            ))),
            [listed] => Ok(HistoryRows(lines_of(listed))),
            several => {
                let names: Vec<&str> = several
                    .iter()
                    .map(|listed| listed.repository.as_str())
                    .collect();
                Err(Error::refused(format!(
                    "{name} is in {}: name one with --repo",
                    names.join(", ")
                )))
            }
        }
    }
}

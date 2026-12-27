//! What an index entry says about older versions: `clean_history` of `scripts/lib/pkg_index.py`. The index is signed, but these fields are
//! not part of the check that refuses it, so a client leaves out what is not well formed and refuses nothing.

use super::validate::{COMMIT, REQUIRES, SEMVER, TIME, TREE, is_match};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Older versions in an entry (`HISTORY_VERSIONS`).
const VERSIONS: usize = 10;
/// Characters of `changes` and `yanked_reason` in an older row (`HISTORY_TEXT`).
const TEXT: usize = 500;

/// The day the version of the entry was first published, when it says so in the right shape.
pub fn first_published(entry: &Value) -> Option<&str> {
    entry
        .get("date")
        .and_then(Value::as_str)
        .filter(|date| is_match(TIME, date))
}

/// The older versions the entry lists that are well formed, one row for each version (the first one counts), newest first, at most ten.
pub fn older_versions(entry: &Value) -> Vec<&Map<String, Value>> {
    let mut seen = BTreeSet::new();
    let mut rows: Vec<&Map<String, Value>> = entry
        .get("versions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter(|row| is_well_formed(row, entry))
        .filter(|row| {
            row.get("version")
                .and_then(Value::as_str)
                .is_some_and(|version| seen.insert(version))
        })
        .collect();
    // a stable sort, as `sorted(..., reverse=True)` of Python keeps rows of one number in their order
    rows.sort_by(|left, right| {
        number_of(right.get("version")).cmp(&number_of(left.get("version")))
    });
    rows.truncate(VERSIONS);
    rows
}

/// `_vkey`: the numbers of a version, empty for what is none.
fn number_of(version: Option<&Value>) -> Vec<u64> {
    version
        .and_then(Value::as_str)
        .into_iter()
        .flat_map(|text| text.split('.'))
        .filter_map(|part| part.trim().parse().ok())
        .collect()
}

/// `_row_problems(row, entry)` finds nothing.
fn is_well_formed(row: &Map<String, Value>, entry: &Value) -> bool {
    let has_shape = [
        ("version", SEMVER),
        ("date", TIME),
        ("commit", COMMIT),
        ("tree", TREE),
        ("requires_core", REQUIRES),
    ]
    .iter()
    .all(|(key, pattern)| {
        row.get(*key)
            .and_then(Value::as_str)
            .is_some_and(|text| is_match(pattern, text))
    });
    let has_texts = ["changes", "yanked_reason"].iter().all(|key| {
        row.get(*key).is_none_or(|value| {
            value
                .as_str()
                .is_some_and(|text| text.chars().count() <= TEXT)
        })
    });
    let current = entry.get("version").and_then(Value::as_str);
    let is_older = current.is_none_or(|version| {
        !is_match(SEMVER, version)
            || number_of(row.get("version")) < number_of(entry.get("version"))
    });
    has_shape
        && has_texts
        && has_upper_bound(row)
        && row.get("path") == entry.get("path")
        && matches!(row.get("yanked"), Some(Value::Bool(_)))
        && is_older
}

/// Not `_max_problem`: `requires_core_max` is absent or a whole number from the level of `requires_core`.
fn has_upper_bound(row: &Map<String, Value>) -> bool {
    let level: Option<u128> = row
        .get("requires_core")
        .and_then(Value::as_str)
        .and_then(|text| text.strip_prefix(">="))
        .and_then(|digits| digits.trim().parse().ok());
    match row.get("requires_core_max") {
        None | Some(Value::Null) => true,
        Some(Value::Number(number)) => number
            .as_i64()
            .map(i128::from)
            .or_else(|| number.as_u64().map(i128::from))
            .is_some_and(|high| {
                level.is_none_or(|low| u128::try_from(high).is_ok_and(|high| high >= low))
            }),
        Some(_) => false,
    }
}

#[cfg(test)]
mod tests;

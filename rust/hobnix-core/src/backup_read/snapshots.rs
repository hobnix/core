//! The read modes `--snapshots` and `--find` of scripts/backup.sh (#1443): what `restic snapshots --json` and `restic find --json` say,
//! as the tab separated lines the old `jq` programs made. A shape the old programs could not read is a failure, so the caller falls
//! back to them.

use crate::Result;
use crate::error::Error;
use crate::system::Host;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The most rows `--find` prints.
const FIND_ROW_LIMIT: usize = 200;

/// A text as `@tsv` of jq writes a cell: tab, line feed, carriage return and backslash are escaped.
pub(crate) fn tsv_text(text: &str) -> String {
    let mut cell = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\t' => cell.push_str("\\t"),
            '\n' => cell.push_str("\\n"),
            '\r' => cell.push_str("\\r"),
            '\\' => cell.push_str("\\\\"),
            other => cell.push(other),
        }
    }
    cell
}

/// The first `count` characters (jq slices by characters).
pub(crate) fn head(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// The first `T` of a time becomes a space (`sub("T"; " ")`).
pub(crate) fn time_cell(text: &str) -> String {
    text.replacen('T', " ", 1)
}

fn unreadable(what: &str) -> Error {
    Error::failed(format!(
        "the answer of restic has an unexpected shape: {what}"
    ))
}

fn parse_list(bytes: &[u8]) -> Result<Vec<Value>> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|cause| unreadable("not JSON").because(cause))?;
    match value {
        Value::Array(items) => Ok(items),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Object(_) => {
            Err(unreadable("not a list"))
        }
    }
}

fn text_of<'a>(item: &'a Value, key: &str) -> Result<&'a str> {
    item.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| unreadable(key))
}

/// A value as `@tsv` writes it: null is empty, a number its digits, a string escaped.
fn cell(value: &Value) -> Result<String> {
    match value {
        Value::Null => Ok(String::new()),
        Value::Bool(flag) => Ok(flag.to_string()),
        Value::Number(number) => Ok(number.to_string()),
        Value::String(text) => Ok(tsv_text(text)),
        Value::Array(_) | Value::Object(_) => Err(unreadable("a cell that is not a plain value")),
    }
}

/// The lines of `--snapshots`: id, time (UTC, to the minute) and tags, oldest first.
///
/// # Errors
/// Failed when restic is not there, ends with an error or answers something else than a list of snapshots.
pub fn snapshot_lines(
    host: &Host,
    repository: &Path,
    password_file: &Path,
    tag: &str,
) -> Result<Vec<String>> {
    let answer = host
        .restic()
        .snapshots(repository, password_file, Some(tag))?;
    let mut items = parse_list(&answer)?;
    for item in &items {
        text_of(item, "time")?;
    }
    items.sort_by(|left, right| {
        let key = |item: &Value| {
            item.get("time")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        key(left).cmp(&key(right))
    });
    let mut lines = Vec::with_capacity(items.len());
    for item in &items {
        let tags = match item.get("tags") {
            Some(Value::Array(tags)) => tags
                .iter()
                .map(cell_text)
                .collect::<Result<Vec<_>>>()?
                .join(","),
            _ => return Err(unreadable("tags")),
        };
        let id = item.get("short_id").map_or(Ok(String::new()), cell)?;
        let time = time_cell(&head(text_of(item, "time")?, 16));
        lines.push(format!("{id}\t{}\t{}", tsv_text(&time), tsv_text(&tags)));
    }
    Ok(lines)
}

/// A tag as `join(",")` of jq writes it (the result is escaped as a whole).
fn cell_text(value: &Value) -> Result<String> {
    match value {
        Value::Null => Ok(String::new()),
        Value::Bool(flag) => Ok(flag.to_string()),
        Value::Number(number) => Ok(number.to_string()),
        Value::String(text) => Ok(text.clone()),
        Value::Array(_) | Value::Object(_) => Err(unreadable("a tag that is not a plain value")),
    }
}

/// The lines of `--find`: snapshot id (8 characters), its time, the path, the type and the bytes; at most 200.
///
/// # Errors
/// Failed when restic is not there, ends with an error or answers something else than a list of matches.
pub fn find_lines(
    host: &Host,
    repository: &Path,
    password_file: &Path,
    word: &str,
) -> Result<Vec<String>> {
    let snapshots = parse_list(&host.restic().snapshots(repository, password_file, None)?)?;
    let mut times = BTreeMap::new();
    for snapshot in &snapshots {
        let id = text_of(snapshot, "id")?;
        let time = snapshot.get("time").and_then(Value::as_str).unwrap_or("");
        times.insert(id.to_string(), head(time, 16));
    }
    let pattern = format!("*{word}*");
    let answer = parse_list(&host.restic().find(repository, password_file, &pattern)?)?;
    let mut lines = Vec::new();
    for entry in &answer {
        let id = text_of(entry, "snapshot")?;
        let time = time_cell(times.get(id).map_or("", String::as_str));
        let Some(Value::Array(matches)) = entry.get("matches") else {
            return Err(unreadable("matches"));
        };
        for file in matches {
            let size = match file.get("size") {
                None | Some(Value::Null | Value::Bool(false)) => "0".to_string(),
                Some(other) => cell(other)?,
            };
            let path = file.get("path").map_or(Ok(String::new()), cell)?;
            let kind = file.get("type").map_or(Ok(String::new()), cell)?;
            lines.push(format!(
                "{}\t{}\t{path}\t{kind}\t{size}",
                tsv_text(&head(id, 8)),
                tsv_text(&time)
            ));
            if lines.len() >= FIND_ROW_LIMIT {
                return Ok(lines);
            }
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests;

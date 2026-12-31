//! `installed.toml` as `save_installed` of scripts/pkg.py writes it: the packages by name, only the five keys, each a quoted text.

use super::PackageRecord;
use toml::{Table, Value};

const KEYS: [&str; 5] = ["version", "applied", "repo", "commit", "tag"];

/// The record of a new install; `applied` of the old one stays.
pub(super) fn of(new: &PackageRecord, old: &Table) -> Table {
    let mut record = Table::new();
    let fields = [
        ("version", &new.version),
        ("repo", &new.repository),
        ("commit", &new.commit),
        ("tag", &new.tag),
    ];
    for (key, value) in fields {
        record.insert(key.to_string(), Value::String(value.clone()));
    }
    if let Some(applied) = old.get("applied") {
        record.insert("applied".to_string(), applied.clone());
    }
    record
}

/// The text of the file.
pub(super) fn text(records: &Table) -> String {
    let mut names: Vec<&String> = records.keys().collect();
    names.sort();
    names
        .into_iter()
        .map(|name| table(name, records.get(name).and_then(Value::as_table)))
        .collect()
}

/// One `[package.<name>]` table and the empty line after it. hobnix writes texts only; a value of another kind was put there by
/// hand and is left out.
fn table(name: &str, record: Option<&Table>) -> String {
    let lines: String = KEYS
        .iter()
        .filter_map(|key| {
            let value = record?.get(*key)?.as_str()?;
            Some(format!("{key} = {}\n", quoted(value.to_string())))
        })
        .collect();
    format!("[package.{name}]\n{lines}\n")
}

/// A text as `json.dumps(text, ensure_ascii=False)` writes it, which TOML reads back.
fn quoted(text: String) -> String {
    serde_json::Value::from(text).to_string()
}

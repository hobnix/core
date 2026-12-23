//! What a manifest states it needs (`declared` of `scripts/pkg_repo.py`): needs, `ram_mb`, `disk_gb`, gpu. `-` = not stated, `?` = cannot be told.

use toml::{Table, Value};

/// The most words a recipe may list as needs.
const MOST_NEEDS: usize = 10;
/// The largest size a manifest may state.
const MOST_SIZE: i64 = 10_000_000;

/// A word of the shape `[a-z][a-z0-9-]{0,30}`.
fn is_need(word: &str) -> bool {
    let mut letters = word.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && word.len() <= 31
        && letters
            .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-')
}

/// The needs of a recipe as a comma list; `?` when they are not a list of valid words.
fn needs_of(manifest: &Table) -> String {
    if manifest.get("kind").and_then(Value::as_str) != Some("recipe") {
        return "-".to_string();
    }
    let Some(found) = manifest.get("needs") else {
        return "-".to_string();
    };
    let words: Option<Vec<&str>> = found
        .as_array()
        .and_then(|items| items.iter().map(Value::as_str).collect());
    match words {
        Some(words) if words.len() <= MOST_NEEDS && words.iter().all(|word| is_need(word)) => {
            if words.is_empty() {
                "-".to_string()
            } else {
                words.join(",")
            }
        }
        _ => "?".to_string(),
    }
}

/// One size of `[app.uses]`: the number, `-` when it is 0 or not there, `?` when it is not a whole number in range.
fn size_of(uses: Option<&Table>, key: &str) -> String {
    match uses.and_then(|table| table.get(key)) {
        None => "-".to_string(),
        Some(Value::Integer(number)) if (0..=MOST_SIZE).contains(number) => {
            if *number == 0 {
                "-".to_string()
            } else {
                number.to_string()
            }
        }
        Some(_) => "?".to_string(),
    }
}

/// `[needs, ram_mb, disk_gb, gpu]`; all `?` for a manifest that was not read.
pub(super) fn declared(manifest: &Table) -> [String; 4] {
    if manifest.is_empty() {
        return std::array::from_fn(|_| "?".to_string());
    }
    let uses = manifest
        .get("app")
        .and_then(Value::as_table)
        .and_then(|app| app.get("uses"))
        .and_then(Value::as_table);
    let gpu_flag = uses.and_then(|table| table.get("gpu")) == Some(&Value::Boolean(true));
    let gpu_listed = manifest
        .get("uses")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("gpu")));
    [
        needs_of(manifest),
        size_of(uses, "ram_mb"),
        size_of(uses, "disk_gb"),
        if gpu_flag || gpu_listed { "yes" } else { "no" }.to_string(),
    ]
}

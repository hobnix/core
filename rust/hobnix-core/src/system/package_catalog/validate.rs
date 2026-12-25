//! The check of a signed package index, as `validate(doc)` of `scripts/lib/pkg_index.py` makes it for a client (not strict): unknown fields
//! are ignored, a field that only the builder checks (`binaries`, `date`, `verified`, `versions`) is not looked at here.

use regex::Regex;
use serde_json::{Map, Value};

const FORMAT: i64 = 1;
const KINDS: [&str; 4] = ["recipe", "extension", "capability", "blueprint"];
/// The keys of `meta` that must be text when they are there (`META_TEXT[1:] + META_PROVENANCE`).
const META_TEXT: [&str; 7] = [
    "title_de",
    "author",
    "license",
    "homepage",
    "changes",
    "source",
    "source_commit",
];

/// Whether `value` matches the pattern as Python's `re.match` with `^...$` reads it: `$` also stands before a last line feed. A pattern
/// that does not compile (the sources are constants of this file) matches nothing, so the index is refused.
pub(super) fn is_match(source: &str, value: &str) -> bool {
    Regex::new(&format!(r"^(?:{source})\n?\z")).is_ok_and(|pattern| pattern.is_match(value))
}

const NAME: &str = "[a-z][a-z0-9-]{0,40}";
pub(super) const SEMVER: &str = r"(0|[1-9]\d{0,8})\.(0|[1-9]\d{0,8})\.(0|[1-9]\d{0,8})";
/// Python's `\s` for text: the white space of Unicode (the regex of this workspace has no `\s`, it is built without `unicode-perl`).
pub(super) const REQUIRES: &str = "[>][=][\\t-\\r\\x1c-\\x20\\x{85}\\x{a0}\\x{1680}\\x{2000}-\\x{200a}\\x{2028}\\x{2029}\\x{202f}\\x{205f}\\x{3000}]*[1-9]\\d*";
pub(super) const COMMIT: &str = "[0-9a-f]{40}";
pub(super) const TREE: &str = "sha256:[0-9a-f]{64}";
const ASSET: &str = r"assets/[0-9a-f]{16}\.webp";
pub(super) const TIME: &str = r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ";
const PATH: &str = "[A-Za-z0-9._/-]+";

/// `str(value)` for what a pattern is matched against: text as it is, nothing as the default, anything else as no match.
fn text<'value>(value: Option<&'value Value>, standard: &'value str) -> &'value str {
    match value {
        None => standard,
        Some(Value::String(text)) => text,
        Some(_) => "\u{0}",
    }
}

fn is_whole(value: Option<&Value>) -> bool {
    value.is_some_and(|number| number.as_i64().is_some() || number.as_u64().is_some())
}

/// What is wrong with the index, one text each; empty when a client may read it.
pub(super) fn problems(document: &Value) -> Vec<String> {
    let Value::Object(document) = document else {
        return vec!["the index is not an object".to_string()];
    };
    let mut found = Vec::new();
    if document.get("format").and_then(Value::as_i64) != Some(FORMAT) {
        return vec![format!("format is not one this core reads ({FORMAT})")];
    }
    let serial = document.get("serial");
    if !is_whole(serial) || serial.and_then(Value::as_i64).is_some_and(|n| n < 0) {
        found.push("serial is not a non-negative integer".to_string());
    }
    for key in ["generated", "expires"] {
        if !is_match(TIME, text(document.get(key), "")) {
            found.push(format!("{key} is not a UTC time like 2026-11-22T04:00:00Z"));
        }
    }
    if found.is_empty() && text(document.get("expires"), "") <= text(document.get("generated"), "")
    {
        found.push("expires is not after generated".to_string());
    }
    let repo = text(document.get("repo"), "");
    if !is_match(NAME, repo) {
        found.push("repo is not a lowercase word".to_string());
    } else if matches!(repo.trim_end_matches('\n'), "core" | "local") {
        found.push(format!("repo {repo} is a reserved name"));
    }
    let Some(Value::Object(packages)) = document.get("packages") else {
        found.push("packages is not an object".to_string());
        return found;
    };
    for (name, entry) in packages {
        found.extend(entry_problems(name, entry));
    }
    found
}

fn entry_problems(name: &str, entry: &Value) -> Vec<String> {
    let mut found = Vec::new();
    let mut bad = |reason: &str| found.push(format!("{name}: {reason}"));
    if !is_match(NAME, name) {
        bad("name is not a lowercase word");
    }
    let Value::Object(entry) = entry else {
        bad("entry is not an object");
        return found;
    };
    if !entry
        .get("kind")
        .and_then(Value::as_str)
        .is_some_and(|kind| KINDS.contains(&kind))
    {
        bad("kind is not one of recipe, extension, capability, blueprint");
    }
    for (key, pattern, reason) in [
        ("version", SEMVER, "version is not semver"),
        ("commit", COMMIT, "commit is not a 40-digit hex id"),
        ("tree", TREE, "tree is not sha256:<64 hex>"),
        (
            "requires_core",
            REQUIRES,
            "requires_core must look like \">=13\"",
        ),
    ] {
        if !is_match(pattern, text(entry.get(key), "")) {
            bad(reason);
        }
    }
    let path = text(entry.get("path"), "");
    if !is_match(PATH, path) || path.split('/').any(|part| part == "..") || path.starts_with('/') {
        bad("path is not allowed");
    }
    for key in ["yanked", "core"] {
        if !matches!(entry.get(key), Some(Value::Bool(_))) {
            bad(&format!("{key} is not true or false"));
        }
    }
    let needs_ok = matches!(entry.get("needs"), Some(Value::Array(items)) if items.iter().all(Value::is_string));
    if !needs_ok {
        bad("needs is not a list of names");
    }
    match entry.get("meta") {
        Some(Value::Object(meta)) => meta_problems(meta, &mut bad),
        _ => bad("meta is not an object"),
    }
    found
}

fn meta_problems(meta: &Map<String, Value>, bad: &mut impl FnMut(&str)) {
    let has_title = match meta.get("title") {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::String(title)) => !title.is_empty(),
        Some(_) => true,
    };
    if !has_title {
        bad("meta.title missing");
    }
    for key in META_TEXT {
        if meta.get(key).is_some_and(|value| !value.is_string()) {
            bad(&format!("meta.{key} is not text"));
        }
    }
    if meta.get("tags").is_some_and(|tags| !tags.is_array()) {
        bad("meta.tags is not a list");
    }
    for key in ["icon", "background"] {
        match meta.get(key) {
            None | Some(Value::Null) => {}
            Some(value) if is_match(ASSET, text(Some(value), "")) => {}
            Some(_) => bad(&format!("meta.{key} is not assets/<hash>.webp")),
        }
    }
    let screenshots_ok = match meta.get("screenshots") {
        None => true,
        Some(Value::Array(shots)) => shots
            .iter()
            .all(|shot| is_match(ASSET, text(Some(shot), ""))),
        Some(_) => false,
    };
    if !screenshots_ok {
        bad("meta.screenshots is not a list of assets/<hash>.webp");
    }
}

#[cfg(test)]
mod tests;

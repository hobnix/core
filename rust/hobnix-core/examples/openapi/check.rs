//! What a `sys` row is (its class, its role, its URL, the read that serves it) and the rules docs/api/sys.toml must meet.

use std::collections::HashMap;

use hobnix_core::api::allow::{CoreRead, Kind};
use toml::Table;

use crate::rows::{ROLES, Row};
use crate::shape::{described, text_of};

/// Words that make a row change something (tests/web-login-test.py has its own list).
const CHANGING: &[&str] = &[
    "plan",
    "start",
    "stop",
    "forget",
    "test",
    "collect",
    "delete",
    "purge",
    "measure",
    "unlock",
    "scheduled",
    "mount-all",
    "event",
    "history-record",
    "alarm",
    "boot",
    "stdin",
    "started",
    "stopping",
];

pub(crate) fn generic(words: &[String]) -> Vec<&str> {
    words
        .iter()
        .map(|word| {
            if word.starts_with('<') {
                "<x>"
            } else {
                word.as_str()
            }
        })
        .collect()
}

/// Row words with <x> to the read that serves them; `true`: the same read with its value in the query instead of the path.
pub(crate) fn reads_map(reads: &[CoreRead]) -> HashMap<Vec<&str>, (&CoreRead, bool)> {
    let mut map = HashMap::new();
    for read in reads {
        let mut base: Vec<&str> = read.words.iter().map(String::as_str).collect();
        base.extend(std::iter::repeat_n("<x>", read.args));
        map.insert(base.clone(), (read, false));
        if read.query.iter().any(|(_, flag)| flag.is_empty()) {
            base.push("<x>");
            map.insert(base, (read, true));
        }
    }
    map
}

pub(crate) fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Tsv => "tsv",
        Kind::Json => "json",
        Kind::Text => "text",
    }
}

pub(crate) fn validate(
    shapes: &Table,
    rows: &[Row],
    reads: &HashMap<Vec<&str>, (&CoreRead, bool)>,
) -> Result<(), String> {
    let paths: HashMap<String, &Row> = rows.iter().map(|row| (row.words.join(" "), row)).collect();
    for (key, value) in shapes {
        let file = "docs/api/sys.toml";
        let row = paths
            .get(key)
            .ok_or_else(|| format!("{file}: '{key}' is no core sys row"))?;
        let shape = value
            .as_table()
            .ok_or_else(|| format!("{file}: '{key}' is no table"))?;
        if let Some(role) = text_of(shape, "role")
            && !ROLES.contains(&role)
        {
            return Err(format!(
                "{file}: '{key}' has unknown role '{role}' ({})",
                ROLES.join(", ")
            ));
        }
        let kind = text_of(shape, "kind");
        if kind.is_none() && !described(shape) {
            continue; // a role-only entry
        }
        let kind = kind.filter(|kind| ["tsv", "json", "text", "bytes"].contains(kind));
        let kind = kind
            .ok_or_else(|| format!("{file}: '{key}' has unknown kind (tsv, json, text, bytes)"))?;
        if shape.contains_key("columns") && shape.contains_key("records") {
            return Err(format!("{file}: '{key}' sets both columns and records"));
        }
        if let Some((read, _)) = reads.get(&generic(&row.words))
            && kind_name(read.kind) != kind
        {
            return Err(format!(
                "{file}: '{key}' says kind {kind}, reads.jsonl says {}",
                kind_name(read.kind)
            ));
        }
    }
    Ok(())
}

pub(crate) fn class_of(row: &Row) -> &'static str {
    let fixed: Vec<&str> = row
        .words
        .iter()
        .map(String::as_str)
        .filter(|word| !word.starts_with('<'))
        .collect();
    let listing = fixed.contains(&"list");
    let changing = fixed
        .iter()
        .any(|word| CHANGING.contains(word) && !(listing && *word == "event"));
    if fixed.contains(&"plan") {
        "plan"
    } else if fixed.contains(&"start") {
        "start"
    } else if changing || row.flags.iter().any(|flag| flag == "changes") {
        "change"
    } else {
        "read"
    }
}

/// The role of the row; every row needs one, and a change cannot be a viewer's (ADR 0012).
pub(crate) fn role_of<'a>(words: &str, class: &str, shape: &'a Table) -> Result<&'a str, String> {
    let role = text_of(shape, "role").ok_or_else(|| {
        format!("no role for 'sys {words}': add role = \"viewer\", \"app-manager\" or \"admin\" to docs/api/sys.toml (ADR 0012)")
    })?;
    if role == "viewer" && ["plan", "start"].contains(&class) {
        return Err(format!(
            "'sys {words}' runs a change and cannot be viewer (docs/api/sys.toml, ADR 0012)"
        ));
    }
    Ok(role)
}

pub(crate) fn url_of(words: &[String]) -> String {
    let segments: Vec<String> = words
        .iter()
        .map(|word| {
            word.strip_prefix('<')
                .and_then(|rest| rest.strip_suffix('>'))
                .map_or_else(|| word.clone(), |name| format!("{{{name}}}"))
        })
        .collect();
    format!("/{}", segments.join("/"))
}

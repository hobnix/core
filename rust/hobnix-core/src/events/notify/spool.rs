//! The spool: events that a media helper in a container left in a shared folder, taken into the event log with `state-db.py emit`.
//! A container is not trusted: only `pkg.<package>.` kinds of a package the server lists, short flat values, small ordinary files
//! that are opened without following a link and without waiting on a pipe.

use super::super::KindFiles;
use super::value::{python_json, python_str};
use crate::system::Scripts;
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

/// Spool files taken per run and folder.
const MAX_SPOOL: usize = 200;
/// Bytes of one spool file.
const MAX_FILE: u64 = 8192;
/// A half-written file older than this is removed.
const STALE: Duration = Duration::from_hours(1);

/// `O_NOFOLLOW | O_NONBLOCK` of Linux; the core has no libc, so the numbers of the architectures a server runs on are here.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(super) const OPEN_FLAGS: i32 = 0o400_000 | 0o4_000;
#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
pub(super) const OPEN_FLAGS: i32 = 0o100_000 | 0o4_000;
#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm")
)))]
compile_error!(
    "OPEN_FLAGS (O_NOFOLLOW | O_NONBLOCK) is known only for Linux on x86_64, aarch64 and arm"
);

fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

static SPOOL_KIND: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"^pkg\.([a-z][a-z0-9-]{0,40})\.[a-z0-9][a-z0-9-]{0,39}$"));
static SPOOL_NAME: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"^ev-[0-9]+-[0-9]+\.json$"));
static SUBJECT: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"^[A-Za-z0-9._-]{1,64}$"));
static KEY: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"^[a-z][a-z0-9_]{0,31}$"));
static POSTER: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"^https?://[^\s]+$"));

fn is(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|regex| regex.is_match(text))
}

/// The packages whose events a container may leave: those with a declaration file, and the `pkg.*` rows of event-kinds.tsv.
fn spool_packages(kinds: &KindFiles) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = kinds.declarations().into_keys().collect();
    let listed = std::fs::read_to_string(kinds.scripts.join("lib").join("event-kinds.tsv"))
        .unwrap_or_default();
    if let Some(row) = SPOOL_KIND.as_ref() {
        names.extend(
            listed
                .lines()
                .filter_map(|line| line.split_once('\t'))
                .filter_map(|(kind, _)| row.captures(kind))
                .filter_map(|found| found.get(1).map(|capture| capture.as_str().to_string())),
        );
    }
    names
}

/// A value python counts as false.
fn is_falsy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::Bool(flag)) => !flag,
        Some(Value::String(text)) => text.is_empty(),
        Some(Value::Number(n)) => n.as_f64() == Some(0.0),
        Some(Value::Array(items)) => items.is_empty(),
        Some(Value::Object(map)) => map.is_empty(),
    }
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(found) if !is_falsy(value) => python_str(found),
        _ => String::new(),
    }
}

/// (kind, subject, text, payload) of a spool file, or None.
pub(super) fn clean_row(raw: &Value, packages: &BTreeSet<String>) -> Option<Event> {
    let raw = raw.as_object()?;
    let kind = raw.get("kind")?.as_str()?;
    let package = SPOOL_KIND.as_ref()?.captures(kind)?.get(1)?.as_str();
    let subject = text_of(raw.get("subject"));
    let payload = match raw.get("payload") {
        Some(Value::Object(map)) => map.clone(),
        found if is_falsy(found) => Map::new(),
        _ => return None,
    };
    if !packages.contains(package) || !is(&SUBJECT, &subject) {
        return None;
    }
    let mut clean = Map::new();
    for (key, value) in payload.into_iter().take(20) {
        if !is(&KEY, &key) || matches!(value, Value::Object(_) | Value::Array(_) | Value::Null) {
            continue;
        }
        let value = if let Value::String(text) = value {
            Value::String(text.chars().take(600).collect())
        } else {
            value
        };
        if key == "poster_url" && !value.as_str().is_some_and(|url| is(&POSTER, url)) {
            continue;
        }
        clean.insert(key, value);
    }
    let text = text_of(raw.get("text")).chars().take(200).collect();
    Some((kind.to_string(), subject, text, clean))
}

/// Kind, subject, text and payload of a spool event.
type Event = (String, String, String, Map<String, Value>);

/// The event in one small ordinary file; None when it is none.
fn read_event(path: &Path, packages: &BTreeSet<String>) -> std::io::Result<Option<Event>> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(OPEN_FLAGS)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    let raw: Option<Value> = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| serde_json::from_str(text).ok());
    Ok(raw.and_then(|raw| clean_row(&raw, packages)))
}

/// Takes the event of one spool file into the log and removes the file; false when it was not taken.
fn take_in(
    path: &Path,
    size: u64,
    packages: &BTreeSet<String>,
    scripts: &dyn Scripts,
    warnings: &mut Vec<String>,
) -> bool {
    let event = if size <= MAX_FILE {
        read_event(path, packages)
    } else {
        Ok(None)
    };
    let (kind, subject, text, payload) = match event {
        Ok(Some(event)) => event,
        Ok(None) => {
            warnings.push(format!("{}: not an event, removed", path.display()));
            std::fs::remove_file(path).unwrap_or_default();
            return false;
        }
        Err(error) => {
            warnings.push(format!("{}: {error}", path.display()));
            return false;
        }
    };
    let payload = (!payload.is_empty()).then(|| python_json(&payload));
    if scripts
        .write_event(&kind, &subject, &text, payload.as_deref())
        .is_err()
    {
        warnings.push(format!(
            "{}: could not be written to the event log, kept",
            path.display()
        ));
        return false;
    }
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(error) => {
            warnings.push(format!("{}: {error}", path.display()));
            false
        }
    }
}

/// Moves the events of one folder into the event log; returns how many. A file that is not an ordinary file of the right name is
/// skipped, one that is not an event is removed, one that could not be written stays for the next run.
pub(super) fn ingest(
    folder: &Path,
    kinds: &KindFiles,
    scripts: &dyn Scripts,
    warnings: &mut Vec<String>,
) -> usize {
    if !std::fs::symlink_metadata(folder).is_ok_and(|metadata| metadata.is_dir()) {
        return 0;
    }
    let mut names: Vec<String> = match std::fs::read_dir(folder) {
        Ok(entries) => entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect(),
        Err(error) => {
            warnings.push(format!("{}: {error}", folder.display()));
            return 0;
        }
    };
    names.sort();
    let packages = spool_packages(kinds);
    let mut taken = 0;
    for name in names.iter().take(MAX_SPOOL * 2) {
        let path = folder.join(name);
        let Ok(found) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !found.is_file() {
            continue;
        }
        if name.starts_with(".tmp-") {
            let age = found
                .modified()
                .ok()
                .and_then(|at| SystemTime::now().duration_since(at).ok());
            if age.is_some_and(|age| age > STALE) {
                std::fs::remove_file(&path).unwrap_or_default();
            }
            continue;
        }
        if !is(&SPOOL_NAME, name) {
            continue;
        }
        if taken >= MAX_SPOOL {
            break;
        }
        if take_in(&path, found.len(), &packages, scripts, warnings) {
            taken += 1;
        }
    }
    taken
}

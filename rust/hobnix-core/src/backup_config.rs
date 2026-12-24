//! `hs backup config` (#1443): what each host snapshot holds of the settings. scripts/backup.sh keeps the table, the headings and every
//! sentence; this prints one machine line per snapshot. It only reads.
//!
//! The old code asked restic once per file: `restic ls <id> <file>` and an exact line match. Here restic lists the settings folder
//! once per snapshot and the same exact line match is made on that list (restic may put a line about the snapshot in front of the
//! paths, and a file whose name only begins like a wanted one, such as `machine.toml.bak`, is another line). A restic that lists only
//! the first level of a folder shows `vendor` but not the files below it: then the vendor folder is listed as well.

#[cfg(test)]
mod tests;

use crate::Result;
use crate::backup_read::{head, time_cell, tsv_text};
use crate::error::Error;
use crate::system::{Host, SystemErrorKind};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// The vendored Nix modules belong to the settings: their lock is the sign that they are in the snapshot.
const VENDOR_LOCK: &str = "vendor/capabilities.lock";
/// The word in the list for the vendored modules.
const VENDOR_WORD: &str = "vendor/";

fn unreadable(what: &str) -> Error {
    Error::failed(format!(
        "the answer of restic has an unexpected shape: {what}"
    ))
}

/// The lines restic printed for `path`, as a set. A restic that ends with an error for a path (it is not in the snapshot) says nothing
/// about it: the old code ignored the exit code too. A restic that is not there at all is a failure.
fn listed(
    host: &Host,
    repository: &Path,
    password_file: &Path,
    snapshot: &str,
    path: &str,
) -> Result<BTreeSet<String>> {
    match host
        .restic()
        .ls(repository, password_file, snapshot, None, path)
    {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::to_string)
            .collect()),
        Err(error) if matches!(error.kind(), SystemErrorKind::Exited(_)) => Ok(BTreeSet::new()),
        Err(error) => Err(error.into()),
    }
}

/// The settings files of one snapshot, in the order of `files`, then `vendor/`: `, ` between them, `-` for none.
fn held_by(
    host: &Host,
    repository: &Path,
    password_file: &Path,
    snapshot: &str,
    nixos_dir: &str,
    files: &[String],
) -> Result<String> {
    let mut lines = listed(host, repository, password_file, snapshot, nixos_dir)?;
    let lock = format!("{nixos_dir}/{VENDOR_LOCK}");
    let vendor = format!("{nixos_dir}/vendor");
    if !lines.contains(&lock) && lines.contains(&vendor) {
        lines.extend(listed(host, repository, password_file, snapshot, &vendor)?);
    }
    let mut held: Vec<&str> = files
        .iter()
        .filter(|file| lines.contains(&format!("{nixos_dir}/{file}")))
        .map(String::as_str)
        .collect();
    if lines.contains(&lock) {
        held.push(VENDOR_WORD);
    }
    if held.is_empty() {
        Ok("-".to_string())
    } else {
        Ok(held.join(", "))
    }
}

/// The lines of `hobnix backup-config list`: `id<TAB>time<TAB>held` for each host snapshot, in the order restic gives them. `id` is
/// the first 8 characters, `time` the first 16 with the `T` as a space, `held` the names of `files` the snapshot holds (in that order,
/// then `vendor/`), `-` for none.
///
/// # Errors
/// Failed when restic is not there, ends with an error for the list of snapshots, or answers a list the old `jq` could not read.
pub fn list_lines(
    host: &Host,
    repository: &Path,
    password_file: &Path,
    nixos_dir: &str,
    files: &[String],
) -> Result<Vec<String>> {
    let answer = host
        .restic()
        .snapshots(repository, password_file, Some("host"))?;
    let value: Value =
        serde_json::from_slice(&answer).map_err(|cause| unreadable("not JSON").because(cause))?;
    let Value::Array(items) = value else {
        return Err(unreadable("not a list"));
    };
    let mut lines = Vec::with_capacity(items.len());
    for item in &items {
        let text = |key: &str| {
            item.get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| unreadable(key))
        };
        let id = head(text("id")?, 8);
        let time = time_cell(&head(text("time")?, 16));
        if id.is_empty() {
            continue;
        }
        let held = held_by(host, repository, password_file, &id, nixos_dir, files)?;
        lines.push(format!("{}\t{}\t{held}", tsv_text(&id), tsv_text(&time)));
    }
    Ok(lines)
}

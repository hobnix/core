//! `hs backup drill [N]` (#1443): does a restore really work? Random files out of the newest shares backup are restored into a fresh
//! folder and compared with the live files. scripts/backup.sh keeps the folder (`mktemp`, `rm`), every sentence the user reads and the
//! two state lines of the drill; this picks, restores and compares, and prints one machine line per file.
//!
//! The three steps are apart so the caller knows what has started: [`pick`] only reads (an error there changes nothing, the caller runs its
//! own code), [`restore`] writes below the target and nothing else (an error there is final: the old code never runs after it), and
//! [`compare`] only reads. A file that did not come back counts as bad.

mod compare;
#[cfg(test)]
mod tests;

use crate::Result;
use crate::error::Error;
use crate::system::{Host, RestoreCall};
use serde_json::Value;
use std::fs;
use std::path::Path;

pub use compare::{DrillRow, Verdict, compare};

/// The snapshot the drill reads.
const SNAPSHOT: &str = "latest";
/// The kind of backup the drill reads.
const TAG: &str = "shares";

/// What [`pick`] and [`restore`] are asked to do.
#[derive(Debug, Clone, Copy)]
pub struct DrillRequest<'a> {
    /// The restic repository directory.
    pub repository: &'a Path,
    /// The file that holds the repository password.
    pub password_file: &'a Path,
}

fn unreadable(what: &str) -> Error {
    Error::failed(format!(
        "the answer of restic has an unexpected shape: {what}"
    ))
}

/// The paths of the files with data in an `ls --json` answer (`select(.type == "file" and .size > 0) | .path`).
fn candidates(answer: &[u8]) -> Result<Vec<String>> {
    let mut paths = Vec::new();
    for line in answer
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let node: Value =
            serde_json::from_slice(line).map_err(|cause| unreadable("not JSON").because(cause))?;
        let is_file = node.get("type").and_then(Value::as_str) == Some("file");
        let has_data = node.get("size").and_then(Value::as_u64).unwrap_or(0) > 0;
        if let (true, true, Some(path)) =
            (is_file, has_data, node.get("path").and_then(Value::as_str))
        {
            paths.push(path.to_string());
        }
    }
    Ok(paths)
}

/// Chooses up to `count` different files of the newest shares backup. `random(bound)` gives a number below `bound` (the caller's system
/// random source), or nothing when it has none; fewer files than `count` gives all of them.
///
/// # Errors
/// Failed when restic is not there, ends with an error, or the answer cannot be read; Refused when `random` has nothing to give. The
/// caller has changed nothing by then. An empty list is not an error: the backup has no file to try.
pub fn pick(
    host: &Host,
    request: &DrillRequest<'_>,
    count: usize,
    random: &mut dyn FnMut(usize) -> Option<usize>,
) -> Result<Vec<String>> {
    let answer = host.restic().ls_json(
        request.repository,
        request.password_file,
        SNAPSHOT,
        Some(TAG),
    )?;
    let mut paths = candidates(&answer)?;
    let wanted = count.min(paths.len());
    for index in 0..wanted {
        let span = paths.len() - index;
        let offset = random(span).filter(|offset| *offset < span);
        let Some(offset) = offset else {
            return Err(Error::refused("no random number available"));
        };
        paths.swap(index, index + offset);
    }
    paths.truncate(wanted);
    Ok(paths)
}

/// Restores exactly `picked` from the newest shares backup into `target`, which must be an empty folder (not a link). restic's text is
/// not passed on; its error output goes to the terminal.
///
/// # Errors
/// Refused before restic is started: nothing to restore, a path that is not a full path, a target that is not an empty folder, not a
/// restic repository, or a password file that is not a file. Failed after that: restic ends with an error.
pub fn restore(
    host: &Host,
    request: &DrillRequest<'_>,
    picked: &[String],
    target: &Path,
) -> Result<()> {
    let is_file = |path: &Path| fs::metadata(path).is_ok_and(|meta| meta.is_file());
    if picked.is_empty() || picked.iter().any(|path| !path.starts_with('/')) {
        return Err(Error::refused("no full paths to restore"));
    }
    if !is_empty_folder(target) {
        return Err(Error::refused("the target is not an empty folder"));
    }
    if !is_file(&request.repository.join("config")) {
        return Err(Error::refused("not a restic repository: no config file"));
    }
    if !is_file(request.password_file) {
        return Err(Error::refused("the password file is not a file"));
    }
    let includes: Vec<&str> = picked.iter().map(String::as_str).collect();
    host.restic_restore()
        .restore(
            &RestoreCall {
                repository: request.repository,
                password_file: request.password_file,
                snapshot: SNAPSHOT,
                tag: Some(TAG),
                target,
                includes: &includes,
            },
            &mut |_| {},
        )
        .map_err(|cause| Error::failed("restic restore failed").because(cause))
}

/// A real folder (a link to one does not count) without any entry.
fn is_empty_folder(path: &Path) -> bool {
    let is_folder = fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
    is_folder && fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none())
}

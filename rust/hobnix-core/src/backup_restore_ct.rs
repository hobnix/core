//! `hs backup restore ct <ct>` (#1443): the data and the restic call of the restore of a partial container. scripts/backup.sh keeps the
//! arguments, the mount of the backup disk, the plan text, the typed name, the lock, the run of the recipe, the stop and the start of the
//! container and every sentence the user reads; this prints machine lines only.
//!
//! [`plan`] only reads: which snapshot of the container counts (the newest one of the tag `ct:<ct>`, and only when it has the tag
//! `partial`) and what restoring it writes. [`apply`] runs `restic restore <snapshot> --target <target> --include <root>` once and says
//! which of the given paths are not below the root afterwards. Its error says whether anything may have changed: [`Error::Refused`] before
//! restic started (backup.sh then runs its own call), [`Error::Failed`] after (backup.sh reports it and never runs its own call).

#[cfg(test)]
mod tests;

use crate::Result;
use crate::error::Error;
use crate::system::{Host, RestoreCall};
use serde_json::Value;
use std::fs;
use std::path::Path;

/// The snapshot that a restore uses, and what it writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The id of the snapshot.
    pub snapshot: String,
    /// The size of the restore in bytes; none when restic could not tell.
    pub size: Option<u64>,
}

/// What [`apply`] is asked to do.
#[derive(Debug, Clone, Copy)]
pub struct RestoreCtRequest<'a> {
    /// The restic repository directory.
    pub repository: &'a Path,
    /// The file that holds the repository password.
    pub password_file: &'a Path,
    /// The id of the snapshot (hex).
    pub snapshot: &'a str,
    /// The folder the files are written below (`/` restores in place, over the live files).
    pub target: &'a Path,
    /// The root folder of the container on the host: the one path that is restored (`--include`).
    pub root: &'a str,
    /// Paths that must exist below `<target><root>` afterwards.
    pub paths: &'a [String],
}

fn unreadable(what: &str) -> Error {
    Error::failed(format!(
        "the answer of restic has an unexpected shape: {what}"
    ))
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]*$`.
fn name_ok(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

/// `^[0-9a-f]{8,64}$`.
fn snapshot_ok(snapshot: &str) -> bool {
    (8..=64).contains(&snapshot.len())
        && snapshot
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The snapshot the old `jq` took: sorted by `time` (a missing time first, equal times in the order restic gave), the LAST one, and it
/// counts only when its tags hold `partial`. An older partial snapshot behind a newer plain one is not looked for.
fn newest_partial(snapshots: &[u8]) -> Result<Option<String>> {
    let value: Value = serde_json::from_slice(snapshots)
        .map_err(|cause| unreadable("snapshots are not JSON").because(cause))?;
    let Value::Array(items) = value else {
        return Err(unreadable("snapshots are not a list"));
    };
    let mut newest: Option<(Option<&str>, &Value)> = None;
    for item in &items {
        let Value::Object(fields) = item else {
            return Err(unreadable("a snapshot is not an object"));
        };
        let time = match fields.get("time") {
            None | Some(Value::Null) => None,
            Some(Value::String(time)) => Some(time.as_str()),
            Some(_) => return Err(unreadable("time")),
        };
        if newest.is_none_or(|(best, _)| time >= best) {
            newest = Some((time, item));
        }
    }
    let Some((_, last)) = newest else {
        return Ok(None);
    };
    let partial = match last.get("tags") {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Array(tags)) => tags.iter().any(|tag| tag.as_str() == Some("partial")),
        Some(_) => return Err(unreadable("tags")),
    };
    if !partial {
        return Ok(None);
    }
    let id = last
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| unreadable("id"))?;
    if !snapshot_ok(id) {
        return Err(unreadable("id"));
    }
    Ok(Some(id.to_string()))
}

/// The snapshot a restore of the container `ct` uses and the size of that restore; none when the container has no partial backup
/// (no snapshot of the tag `ct:<ct>`, or the newest one is not partial). A size restic cannot give is none (the old code showed 0).
///
/// # Errors
/// Refused when `ct` has a bad shape. Failed when restic is not there, ends with an error or answers something unexpected for the list
/// of snapshots (a failing size is not an error).
pub fn plan(
    host: &Host,
    repository: &Path,
    password_file: &Path,
    ct: &str,
) -> Result<Option<Plan>> {
    if !name_ok(ct) {
        return Err(Error::refused("not the name of a container"));
    }
    let restic = host.restic();
    let tag = format!("ct:{ct}");
    let listed = restic.snapshots(repository, password_file, Some(&tag))?;
    let Some(snapshot) = newest_partial(&listed)? else {
        return Ok(None);
    };
    let size = restic
        .restore_size_stats(repository, password_file, &snapshot)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|stats| stats.get("total_size").and_then(Value::as_u64));
    Ok(Some(Plan { snapshot, size }))
}

/// The lines of `hobnix backup-restore-ct plan`: `snapshot<TAB>id` and `size<TAB>bytes|-`, or `none`.
#[must_use]
pub fn plan_lines(plan: Option<&Plan>) -> Vec<String> {
    match plan {
        None => vec!["none".to_string()],
        Some(plan) => vec![
            format!("snapshot\t{}", plan.snapshot),
            format!(
                "size\t{}",
                plan.size
                    .map_or_else(|| "-".to_string(), |bytes| bytes.to_string())
            ),
        ],
    }
}

/// Runs `restic restore <snapshot> --target <target> --include <root>` (it overwrites the files of the snapshot below the target and
/// deletes nothing). Each line restic writes to its standard output goes to `restic_text` while it runs. Returns the paths of the request
/// that do not exist as `<target><root><path>` afterwards (restic restores nothing, without an error, for what is not in the snapshot).
///
/// # Errors
/// Refused before restic is started: the snapshot is not a hex id, the root or a path is not absolute, the target is not a folder, the
/// folder is not a restic repository (no `config` file), or the password file is not a file. Failed after that: restic ends with an
/// error (files may have been written by then).
pub fn apply(
    host: &Host,
    request: &RestoreCtRequest<'_>,
    restic_text: &mut dyn FnMut(&str),
) -> Result<Vec<String>> {
    let is_file = |path: &Path| fs::metadata(path).is_ok_and(|meta| meta.is_file());
    if !snapshot_ok(request.snapshot) {
        return Err(Error::refused("not a snapshot id"));
    }
    if !request.root.starts_with('/') || request.paths.iter().any(|path| !path.starts_with('/')) {
        return Err(Error::refused("a path is not a full path"));
    }
    if !request.target.is_dir() {
        return Err(Error::refused("the target is not a folder"));
    }
    if !is_file(&request.repository.join("config")) {
        return Err(Error::refused("not a restic repository: no config file"));
    }
    if !is_file(request.password_file) {
        return Err(Error::refused("the password file is not a file"));
    }
    host.restic_restore()
        .restore(
            &RestoreCall {
                repository: request.repository,
                password_file: request.password_file,
                snapshot: request.snapshot,
                tag: None,
                target: request.target,
                includes: &[request.root],
            },
            restic_text,
        )
        .map_err(|cause| Error::failed("restic restore failed").because(cause))?;
    let base = format!("{}{}", request.target.display(), request.root);
    Ok(request
        .paths
        .iter()
        .filter(|path| !Path::new(&format!("{base}{path}")).exists())
        .cloned()
        .collect())
}
